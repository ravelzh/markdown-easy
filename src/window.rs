//! Hauptfenster: Lesemodus, Editor, Suche, Gliederung und Vollbild-Steuerung.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use gtk::glib::variant::ToVariant;
use gtk::prelude::*;
use gtk::{gdk, gio, glib, pango};
use sourceview5::prelude::*;

use crate::io::{
    FileWatcher, SUPPORTED_PATTERNS, base_uri, is_markdown_path, mark_recent, read_file_async,
    recent_files, write_file_async,
};
use crate::markdown::{DocStats, PREVIEW_LIMIT_CHARS};
use crate::preview::Preview;
use crate::settings::{Settings, ThemeMode, ViewMode};
use crate::theme;
use crate::zoom::Zoom;

pub struct AppWindow {
    window: gtk::ApplicationWindow,
    title: gtk::Label,
    save_box: gtk::Box,
    statusbar: gtk::Box,
    status_path: gtk::Label,
    status_stats: gtk::Label,
    buffer: sourceview5::Buffer,
    view: sourceview5::View,
    editor_scroller: gtk::ScrolledWindow,
    preview_scroller: gtk::ScrolledWindow,
    preview: Preview,
    paned: gtk::Paned,
    mode_buttons: Vec<gtk::ToggleButton>,
    width_toggle: gtk::ToggleButton,
    width_switch: RefCell<gtk::Switch>,
    unfullscreen_button: gtk::Button,
    toc_button: gtk::MenuButton,
    toc_popover: gtk::Popover,
    toc_list: gtk::Box,
    open_popover: gtk::Popover,
    open_list: gtk::Box,
    menu_button: gtk::MenuButton,
    menu_popover: gtk::Popover,
    menu_list: gtk::Box,
    theme_buttons: RefCell<Vec<gtk::ToggleButton>>,
    zoom_button: RefCell<gtk::Button>,
    search_bar: gtk::Box,
    replace_row: gtk::Box,
    search_entry: gtk::SearchEntry,
    case_toggle: gtk::ToggleButton,
    replace_entry: gtk::Entry,
    search_toggle: gtk::ToggleButton,
    match_label: gtk::Label,
    search_settings: sourceview5::SearchSettings,
    search_context: sourceview5::SearchContext,
    zoom: Zoom,
    settings: RefCell<Settings>,
    path: RefCell<Option<PathBuf>>,
    watcher: FileWatcher,
    status_flash: RefCell<Option<String>>,
    mode: Cell<ViewMode>,
    theme_mode: Cell<ThemeMode>,
    original_theme_name: RefCell<Option<String>>,
    original_prefer_dark: Cell<bool>,
    saved_paned: Cell<i32>,
    preview_pending: Cell<bool>,
    syncing_widgets: Cell<bool>,
    closing: Cell<bool>,
}

pub fn present(app: &gtk::Application, path: Option<PathBuf>) {
    let win = AppWindow::build(app);
    match path {
        Some(path) => win.load_path(path),
        None => {
            // Leeres Dokument beginnt direkt im Quelltext-Editor.
            win.set_view_mode(ViewMode::Editor, false);
            win.schedule_preview();
        }
    }
    win.window.present();
}

impl AppWindow {
    fn build(app: &gtk::Application) -> Rc<Self> {
        let settings = Settings::load();

        // --- Quelltext-Editor ------------------------------------------------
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

        let editor_scroller = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vexpand(true)
            .hexpand(true)
            .child(&view)
            .build();

        // --- Vorschau (verzögerte WebView) -----------------------------------
        let preview = Preview::new(
            theme::dark(),
            settings.full_width,
            settings.gpu && crate::gpu::is_active(),
        );
        let preview_scroller = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vscrollbar_policy(gtk::PolicyType::Never)
            .vexpand(true)
            .hexpand(true)
            .child(&preview.widget())
            .build();

        let paned = gtk::Paned::builder()
            .orientation(gtk::Orientation::Horizontal)
            .wide_handle(true)
            .shrink_start_child(false)
            .shrink_end_child(false)
            .start_child(&editor_scroller)
            .end_child(&preview_scroller)
            .build();
        paned.set_position(settings.paned);

        // --- Such- und Ersetzen-Leiste ---------------------------------------
        let search_settings = sourceview5::SearchSettings::new();
        search_settings.set_wrap_around(true);
        search_settings.set_case_sensitive(false);
        let search_context = sourceview5::SearchContext::new(&buffer, Some(&search_settings));
        search_context.set_highlight(true);

        let search_entry = gtk::SearchEntry::builder()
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

        let prev_button = gtk::Button::builder()
            .icon_name("go-up-symbolic")
            .tooltip_text("Vorheriger Treffer (Shift+F3)")
            .action_name("win.search-prev")
            .build();

        let next_button = gtk::Button::builder()
            .icon_name("go-down-symbolic")
            .tooltip_text("Nächster Treffer (Enter / F3)")
            .action_name("win.search-next")
            .build();

        let close_button = gtk::Button::builder()
            .icon_name("window-close-symbolic")
            .tooltip_text("Suche schließen (Esc)")
            .action_name("win.search-close")
            .build();

        let search_row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        search_row.append(&search_entry);
        search_row.append(&case_toggle);
        search_row.append(&match_label);
        search_row.append(&prev_button);
        search_row.append(&next_button);
        search_row.append(&close_button);

        let replace_entry = gtk::Entry::builder()
            .placeholder_text("Ersetzen durch…")
            .hexpand(true)
            .build();
        let replace_button = gtk::Button::builder()
            .label("Ersetzen")
            .action_name("win.replace")
            .build();
        let replace_all_button = gtk::Button::builder()
            .label("Alle ersetzen")
            .action_name("win.replace-all")
            .build();

        let replace_row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        replace_row.append(&replace_entry);
        replace_row.append(&replace_button);
        replace_row.append(&replace_all_button);
        replace_row.set_visible(false);

        let search_bar = gtk::Box::new(gtk::Orientation::Vertical, 4);
        search_bar.add_css_class("search-bar");
        search_bar.set_visible(false);
        search_bar.append(&search_row);
        search_bar.append(&replace_row);

        // --- Kopfleiste ------------------------------------------------------
        let header = gtk::HeaderBar::new();
        header.add_css_class("flat");

        let new_button = gtk::Button::builder()
            .icon_name("document-new-symbolic")
            .tooltip_text("Neues Dokument (Ctrl+N)")
            .action_name("win.new")
            .build();
        header.pack_start(&new_button);

        let open_list = gtk::Box::new(gtk::Orientation::Vertical, 2);
        open_list.set_margin_top(8);
        open_list.set_margin_bottom(8);
        open_list.set_margin_start(8);
        open_list.set_margin_end(8);
        let open_popover = gtk::Popover::builder().child(&open_list).build();
        let open_button = gtk::MenuButton::builder()
            .label("Öffnen")
            .tooltip_text("Datei öffnen oder zuletzt geöffnet (Ctrl+O)")
            .always_show_arrow(true)
            .popover(&open_popover)
            .build();
        header.pack_start(&open_button);

        let save_button = gtk::Button::builder()
            .label("Speichern")
            .tooltip_text("Speichern (Ctrl+S)")
            .action_name("win.save")
            .build();
        let save_as_model = gio::Menu::new();
        save_as_model.append(Some("Speichern unter…"), Some("win.save-as"));
        let save_as_button = gtk::MenuButton::builder()
            .icon_name("pan-down-symbolic")
            .tooltip_text("Speichern unter… (Ctrl+Shift+S)")
            .menu_model(&save_as_model)
            .build();

        let save_box = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        save_box.add_css_class("linked");
        save_box.append(&save_button);
        save_box.append(&save_as_button);
        header.pack_start(&save_box);

        let title = gtk::Label::new(Some("Unbenannt.md"));
        title.add_css_class("doc-title");
        title.set_ellipsize(pango::EllipsizeMode::Middle);
        header.set_title_widget(Some(&title));

        // Rechts: Ansicht-Umschalter, Volle Breite, Gliederung, Suche, Vollbild-Zurück, Menü
        let mode_box = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        mode_box.add_css_class("linked");
        let mut mode_buttons: Vec<gtk::ToggleButton> = Vec::with_capacity(3);
        for mode in ViewMode::ALL {
            let button = gtk::ToggleButton::builder()
                .icon_name(mode.icon())
                .tooltip_text(mode.tooltip())
                .build();
            if let Some(first) = mode_buttons.first() {
                button.set_group(Some(first));
            }
            mode_box.append(&button);
            mode_buttons.push(button);
        }

        let width_toggle = gtk::ToggleButton::builder()
            .icon_name("object-flip-horizontal-symbolic")
            .active(settings.full_width)
            .tooltip_text("Volle Seitenbreite umschalten – ideal für große Tabellen (F8)")
            .build();

        let toc_list = gtk::Box::new(gtk::Orientation::Vertical, 1);
        toc_list.set_margin_top(6);
        toc_list.set_margin_bottom(6);
        toc_list.set_margin_start(6);
        toc_list.set_margin_end(6);
        let toc_scroller = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .propagate_natural_width(true)
            .max_content_height(420)
            .min_content_width(240)
            .max_content_width(420)
            .child(&toc_list)
            .build();
        let toc_popover = gtk::Popover::builder().child(&toc_scroller).build();
        let toc_button = gtk::MenuButton::builder()
            .icon_name("view-list-symbolic")
            .tooltip_text("Gliederung / Inhaltsverzeichnis (F7)")
            .popover(&toc_popover)
            .visible(false)
            .build();

        let search_toggle = gtk::ToggleButton::builder()
            .icon_name("system-search-symbolic")
            .tooltip_text("Suchen (Ctrl+F)")
            .build();

        let unfullscreen_button = gtk::Button::builder()
            .icon_name("view-restore-symbolic")
            .tooltip_text("Vollbild verlassen (F11 / Esc)")
            .action_name("win.toggle-fullscreen")
            .visible(false)
            .build();

        let menu_list = gtk::Box::new(gtk::Orientation::Vertical, 1);
        menu_list.set_width_request(308);
        menu_list.set_margin_top(10);
        menu_list.set_margin_bottom(10);
        menu_list.set_margin_start(10);
        menu_list.set_margin_end(10);
        let menu_popover = gtk::Popover::builder().child(&menu_list).build();
        let menu_button = gtk::MenuButton::builder()
            .icon_name("open-menu-symbolic")
            .tooltip_text("Menü (F10)")
            .popover(&menu_popover)
            .build();

        header.pack_end(&menu_button);
        header.pack_end(&unfullscreen_button);
        header.pack_end(&search_toggle);
        header.pack_end(&toc_button);
        header.pack_end(&width_toggle);
        header.pack_end(&mode_box);

        // --- Statusleiste ----------------------------------------------------
        let statusbar = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        statusbar.add_css_class("statusbar");

        let status_path = gtk::Label::new(Some("Neues Dokument"));
        status_path.set_xalign(0.0);
        status_path.set_hexpand(true);
        status_path.set_ellipsize(pango::EllipsizeMode::Middle);

        let status_stats = gtk::Label::new(None);
        status_stats.set_xalign(1.0);

        statusbar.append(&status_path);
        statusbar.append(&status_stats);

        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root.append(&search_bar);
        root.append(&paned);
        root.append(&statusbar);

        let window = gtk::ApplicationWindow::builder()
            .application(app)
            .title(crate::APP_NAME)
            .default_width(settings.width)
            .default_height(settings.height)
            .child(&root)
            .build();
        window.set_titlebar(Some(&header));

        let zoom = Zoom::new(settings.zoom);
        zoom.attach(&view, "zoom-editor", 14.5);

        let initial_view = settings.view;
        let initial_theme = settings.theme;
        let saved_paned = settings.paned;
        let original_theme_name = gtk::Settings::default()
            .and_then(|s| s.gtk_theme_name())
            .map(|name| name.to_string());
        let original_prefer_dark =
            gtk::Settings::default().is_some_and(|s| s.is_gtk_application_prefer_dark_theme());

        let win = Rc::new(AppWindow {
            window,
            title,
            save_box,
            statusbar,
            status_path,
            status_stats,
            buffer,
            view,
            editor_scroller,
            preview_scroller,
            preview,
            paned,
            mode_buttons,
            width_toggle,
            width_switch: RefCell::new(gtk::Switch::new()),
            unfullscreen_button,
            toc_button,
            toc_popover,
            toc_list,
            open_popover,
            open_list,
            menu_button,
            menu_popover,
            menu_list,
            theme_buttons: RefCell::new(Vec::new()),
            zoom_button: RefCell::new(gtk::Button::new()),
            search_bar,
            replace_row,
            search_entry,
            case_toggle,
            replace_entry,
            search_toggle,
            match_label,
            search_settings,
            search_context,
            zoom,
            settings: RefCell::new(settings),
            path: RefCell::new(None),
            watcher: FileWatcher::new(),
            status_flash: RefCell::new(None),
            mode: Cell::new(initial_view),
            theme_mode: Cell::new(initial_theme),
            original_theme_name: RefCell::new(original_theme_name),
            original_prefer_dark: Cell::new(original_prefer_dark),
            saved_paned: Cell::new(saved_paned),
            preview_pending: Cell::new(false),
            syncing_widgets: Cell::new(false),
            closing: Cell::new(false),
        });

        win.wire_actions();
        win.wire_events();
        win.build_menu();
        win.apply_gtk_theme(initial_theme);
        win.preview.set_zoom(win.zoom.percent());
        win.refresh_scheme();
        win.set_view_mode(initial_view, false);
        win.update_chrome();
        win.update_status();
        win
    }

    // ------------------------------------------------------------- Aktionen

    fn wire_actions(self: &Rc<Self>) {
        self.add_simple_action("new", |s| s.new_document());
        self.add_simple_action("open", |s| s.open_dialog());
        self.add_simple_action("save", |s| s.save(false, None));
        self.add_simple_action("save-as", |s| s.save(true, None));
        self.add_simple_action("print", |s| s.preview.print(&s.window));
        self.add_simple_action("zoom-in", |s| {
            if s.zoom.step(1) {
                s.after_zoom();
            }
        });
        self.add_simple_action("zoom-out", |s| {
            if s.zoom.step(-1) {
                s.after_zoom();
            }
        });
        self.add_simple_action("zoom-reset", |s| {
            if s.zoom.reset() {
                s.after_zoom();
            }
        });
        self.add_simple_action("view-editor", |s| s.set_view_mode(ViewMode::Editor, true));
        self.add_simple_action("view-split", |s| s.set_view_mode(ViewMode::Split, true));
        self.add_simple_action("view-viewer", |s| s.set_view_mode(ViewMode::Viewer, true));
        self.add_simple_action("toggle-width", |s| {
            s.set_full_width(!s.preview.is_full_width());
        });
        self.add_simple_action("toc", |s| {
            if s.toc_button.is_visible() {
                s.toc_button.popup();
            }
        });
        self.add_simple_action("theme-cycle", |s| {
            let next = match s.theme_mode.get() {
                ThemeMode::System => ThemeMode::Dark,
                ThemeMode::Dark => ThemeMode::Light,
                ThemeMode::Light => ThemeMode::System,
            };
            s.set_theme_mode(next);
        });
        self.add_simple_action("find", |s| s.show_search(false));
        self.add_simple_action("find-replace", |s| s.show_search(true));
        self.add_simple_action("search-next", |s| s.find_step(true));
        self.add_simple_action("search-prev", |s| s.find_step(false));
        self.add_simple_action("search-close", |s| s.hide_search());
        self.add_simple_action("replace", |s| s.replace_current());
        self.add_simple_action("replace-all", |s| s.replace_all());
        self.add_simple_action("toggle-fullscreen", |s| {
            if s.window.is_fullscreen() {
                s.window.unfullscreen();
            } else {
                s.window.fullscreen();
            }
        });
        self.add_simple_action("menu", |s| s.menu_button.popup());
        self.add_simple_action("quit", |s| s.window.close());

        let initial_view = self.mode.get().as_str();
        let view_action = gio::SimpleAction::new_stateful(
            "view-mode",
            Some(glib::VariantTy::STRING),
            &initial_view.to_variant(),
        );
        {
            let s = self.clone();
            view_action.connect_activate(move |action, parameter| {
                let mode = match parameter.and_then(|v| v.get::<String>()) {
                    Some(val) => match ViewMode::parse(&val) {
                        Some(m) => m,
                        None => return,
                    },
                    None => s.mode.get().next(),
                };
                action.set_state(&mode.as_str().to_variant());
                s.set_view_mode(mode, true);
            });
        }
        self.window.add_action(&view_action);
    }

    fn add_simple_action(self: &Rc<Self>, name: &str, handler: impl Fn(&Rc<Self>) + 'static) {
        let action = gio::SimpleAction::new(name, None);
        let s = self.clone();
        action.connect_activate(move |_, _| handler(&s));
        self.window.add_action(&action);
    }

    // ------------------------------------------------------------- Ereignisse

    fn wire_events(self: &Rc<Self>) {
        let s = self.clone();
        self.buffer.connect_changed(move |_| s.schedule_preview());

        let s = self.clone();
        self.buffer
            .connect_modified_changed(move |_| s.update_chrome());

        for (index, button) in self.mode_buttons.iter().enumerate() {
            let s = self.clone();
            let mode = ViewMode::ALL[index];
            button.connect_toggled(move |btn| {
                if !s.syncing_widgets.get() && btn.is_active() && s.mode.get() != mode {
                    s.set_view_mode(mode, true);
                }
            });
        }

        let s = self.clone();
        self.width_toggle.connect_toggled(move |btn| {
            if !s.syncing_widgets.get() {
                s.set_full_width(btn.is_active());
            }
        });

        let s = self.clone();
        self.paned.connect_position_notify(move |paned| {
            if s.mode.get() == ViewMode::Split {
                s.saved_paned.set(paned.position().max(180));
            }
        });

        // Vollbild-Status: Statusleiste ausblenden, Zurück-Knopf in Kopfleiste zeigen.
        let s = self.clone();
        self.window.connect_fullscreened_notify(move |_| {
            s.update_chrome();
        });

        // Escape: erst Suche schließen, im Vollbild-Lesemodus auch Vollbild verlassen.
        let key_ctl = gtk::EventControllerKey::new();
        key_ctl.set_propagation_phase(gtk::PropagationPhase::Capture);
        {
            let s = self.clone();
            key_ctl.connect_key_pressed(move |_, key, _, _| {
                if key == gdk::Key::Escape {
                    if s.search_bar.is_visible() {
                        s.hide_search();
                        return glib::Propagation::Stop;
                    }
                    if s.window.is_fullscreen() && !s.mode.get().shows_editor() {
                        s.window.unfullscreen();
                        return glib::Propagation::Stop;
                    }
                }
                glib::Propagation::Proceed
            });
        }
        self.window.add_controller(key_ctl);

        // Klick auf lokale Markdown-Links in der Vorschau öffnet das Zieldokument.
        {
            let s = self.clone();
            self.preview.connect_open_file(move |target| {
                s.confirm_unsaved_then(move |w| w.load_path(target))
            });
        }

        // Trefferzahl aus der WebKit-Lesesuche übernehmen.
        {
            let s = self.clone();
            self.preview.connect_search_count(move |count| {
                if !s.mode.get().shows_editor() {
                    s.set_match_count_text(count.map(|c| c as i32));
                }
            });
        }

        self.wire_scroll_sync();
        self.wire_zoom_wheel(&self.view);
        self.wire_zoom_wheel(&self.preview.widget());
        self.wire_drag_and_drop();
        self.wire_close();

        // Suche & Ersetzen
        let s = self.clone();
        self.search_toggle.connect_toggled(move |btn| {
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
        self.search_entry
            .connect_search_changed(move |_| s.apply_search_text());

        let s = self.clone();
        self.case_toggle.connect_toggled(move |btn| {
            s.search_settings.set_case_sensitive(btn.is_active());
            s.apply_search_text();
        });

        let s = self.clone();
        self.search_entry
            .connect_activate(move |_| s.find_step(true));

        let s = self.clone();
        self.search_entry
            .connect_stop_search(move |_| s.hide_search());

        let s = self.clone();
        self.replace_entry
            .connect_activate(move |_| s.replace_current());

        let s = self.clone();
        self.search_context
            .connect_occurrences_count_notify(move |_| {
                if s.mode.get().shows_editor() {
                    s.update_editor_match_label();
                }
            });

        // Popover bei Bedarf frisch füllen.
        let s = self.clone();
        self.open_popover
            .connect_show(move |_| s.refresh_open_popover());

        let s = self.clone();
        self.toc_popover
            .connect_show(move |_| s.refresh_toc_popover());

        // System-Theme live verfolgen.
        let s = self.clone();
        theme::watch(move || s.refresh_scheme());

        let s = self.clone();
        self.window.connect_map(move |_| {
            s.log_backends();
            if s.theme_mode.get() == ThemeMode::System {
                s.refresh_scheme();
            } else {
                s.verify_gtk_theme();
            }
        });
    }

    // --------------------------------------------------- Ansicht & Vollbreite

    fn set_view_mode(self: &Rc<Self>, mode: ViewMode, persist: bool) {
        let previous_mode = self.mode.replace(mode);
        let reader_line = (!previous_mode.shows_editor() && mode.shows_editor())
            .then(|| self.preview.current_line())
            .flatten();
        let sync_from_editor = previous_mode == ViewMode::Editor && mode.shows_preview();

        if persist {
            self.settings.borrow_mut().view = mode;
        }

        self.editor_scroller.set_visible(mode.shows_editor());
        self.preview_scroller.set_visible(mode.shows_preview());
        if mode == ViewMode::Split {
            self.paned.set_position(self.saved_paned.get());
        }

        self.syncing_widgets.set(true);
        for (index, button) in self.mode_buttons.iter().enumerate() {
            button.set_active(index == mode.index());
        }
        self.syncing_widgets.set(false);

        if let Some(action) = self
            .window
            .lookup_action("view-mode")
            .and_then(|a| a.downcast::<gio::SimpleAction>().ok())
        {
            action.set_state(&mode.as_str().to_variant());
        }

        self.update_chrome();

        // Leseposition nahtlos zwischen Lesemodus und Quelltext übergeben.
        if let Some(line) = reader_line.filter(|&l| l > 1)
            && let Some(mut iter) = self.buffer.iter_at_line((line - 1) as i32)
        {
            self.buffer.place_cursor(&iter);
            let view = self.view.clone();
            glib::idle_add_local_once(move || {
                view.scroll_to_iter(&mut iter, 0.08, true, 0.0, 0.08);
            });
        }

        if sync_from_editor {
            self.refresh_preview();
            self.sync_preview_scroll_now();
            self.update_status();
        } else {
            self.schedule_preview();
        }

        // Offene Suche auf den neuen Modus umschalten.
        if self.search_bar.is_visible() {
            if !mode.shows_editor() {
                self.replace_row.set_visible(false);
                self.search_settings.set_search_text(Some(""));
            } else {
                self.preview.search_finish();
            }
            self.apply_search_text();
        }

        if mode.shows_editor() {
            self.view.grab_focus();
        } else {
            self.preview.widget().grab_focus();
        }
    }

    fn set_full_width(&self, full_width: bool) {
        self.preview.set_full_width(full_width);
        {
            let mut settings = self.settings.borrow_mut();
            settings.full_width = full_width;
            settings.save();
        }
        self.syncing_widgets.set(true);
        self.width_toggle.set_active(full_width);
        self.width_switch.borrow().set_active(full_width);
        self.syncing_widgets.set(false);
        self.update_status();
    }

    fn update_chrome(&self) {
        let modified = self.buffer.is_modified();
        let name = self.suggested_name();
        let marker = if modified { " •" } else { "" };
        let title_str = format!("{name}{marker}");
        self.window.set_title(Some(&title_str));
        self.title.set_text(&title_str);

        let full_path = self.path.borrow().as_ref().map(|p| p.display().to_string());
        self.title.set_tooltip_text(full_path.as_deref());

        let mode = self.mode.get();
        let fullscreen = self.window.is_fullscreen();

        // Im reinen Lesemodus ohne ungespeicherte Änderungen bleibt „Speichern" dezent ausgeblendet.
        self.save_box.set_visible(mode.shows_editor() || modified);
        self.width_toggle.set_visible(mode.shows_preview());
        self.unfullscreen_button.set_visible(fullscreen);
        self.statusbar.set_visible(!fullscreen);
    }

    // ------------------------------------------------------- Gliederung (TOC)

    fn refresh_toc_popover(self: &Rc<Self>) {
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

    fn jump_to_heading(&self, id: &str, line: usize) {
        // Editor-Cursor auf die Überschrift setzen, damit ein Moduswechsel exakt dort landet.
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

    // ------------------------------------------------------------- Theme & GPU

    fn set_gpu(&self, enabled: bool) {
        {
            let mut settings = self.settings.borrow_mut();
            settings.gpu = enabled;
            settings.save();
        }
        self.preview.set_gpu(enabled && crate::gpu::is_active());
    }

    fn set_theme_mode(self: &Rc<Self>, mode: ThemeMode) {
        self.theme_mode.set(mode);
        self.syncing_widgets.set(true);
        for (index, button) in self.theme_buttons.borrow().iter().enumerate() {
            button.set_active(ThemeMode::ALL[index] == mode);
        }
        self.syncing_widgets.set(false);

        {
            let mut settings = self.settings.borrow_mut();
            settings.theme = mode;
            settings.save();
        }
        self.apply_gtk_theme(mode);
        self.verify_gtk_theme();
    }

    fn apply_gtk_theme(&self, mode: ThemeMode) {
        let Some(settings) = gtk::Settings::default() else {
            return;
        };
        let original = self.original_theme_name.borrow().clone();
        set_theme_name(&settings, original.as_deref());
        match mode {
            ThemeMode::System => set_prefer_dark(&settings, self.original_prefer_dark.get()),
            ThemeMode::Dark => set_prefer_dark(&settings, true),
            ThemeMode::Light => set_prefer_dark(&settings, false),
        }
    }

    fn verify_gtk_theme(self: &Rc<Self>) {
        let s = self.clone();
        glib::idle_add_local_once(move || {
            let mode = s.theme_mode.get();
            if mode != ThemeMode::System {
                let want_dark = mode == ThemeMode::Dark;
                if theme::dark_for(&s.view) != want_dark
                    && let (Some(settings), Some(fallback)) =
                        (gtk::Settings::default(), fallback_theme(want_dark))
                {
                    set_theme_name(&settings, Some(fallback));
                }
            }
            s.refresh_scheme();
        });
    }

    fn refresh_scheme(&self) {
        let dark = match self.theme_mode.get() {
            ThemeMode::System => theme::dark_for(&self.view),
            ThemeMode::Dark => true,
            ThemeMode::Light => false,
        };
        let scheme_id = if dark { "oblivion" } else { "classic" };
        let manager = sourceview5::StyleSchemeManager::default();

        let mut background = None;
        let mut foreground = None;
        if let Some(scheme) = manager.scheme(scheme_id) {
            self.buffer.set_style_scheme(Some(&scheme));
            if let Some(style) = scheme.style("text") {
                background = style.background().map(|c| c.to_string());
                foreground = style.foreground().map(|c| c.to_string());
            }
        }
        self.preview
            .set_theme(dark, background.as_deref(), foreground.as_deref());
    }

    fn log_backends(&self) {
        if std::env::var_os("MARKDOWN_EASY_DEBUG").is_none() {
            return;
        }
        let backend = gtk::gdk::Display::default()
            .map(|d| d.name().to_string())
            .unwrap_or_default();
        let renderer = self
            .window
            .native()
            .and_then(|n| n.renderer())
            .map(|r| r.type_().name().to_string())
            .unwrap_or_else(|| "unbekannt".to_string());
        eprintln!(
            "[gpu] Display={backend} GSK-Renderer={renderer} WebViewInitialisiert={} GpuAktiv={} Fallback={:?}",
            self.preview.is_initialized(),
            crate::gpu::is_active(),
            crate::gpu::fallback_reason()
        );
    }

    // --------------------------------------------------- Scroll, Zoom & Drop

    /// Zeilengenauer Scroll-Gleichlauf anhand der obersten sichtbaren Quelltextzeile.
    fn wire_scroll_sync(self: &Rc<Self>) {
        let s = self.clone();
        let editor_adj = self.editor_scroller.vadjustment();
        editor_adj.connect_value_changed(move |_| {
            if s.preview_scroller.is_visible() && s.editor_scroller.is_visible() {
                s.sync_preview_scroll_now();
            }
        });
    }

    fn sync_preview_scroll_now(&self) {
        let adj = self.editor_scroller.vadjustment();
        let span = (adj.upper() - adj.page_size()).max(0.0);
        let fraction = if span > 0.0 {
            ((adj.value() - adj.lower()) / span).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let vis = self.view.visible_rect();
        let (iter, line_y) = self.view.line_at_y(vis.y());
        let (_, line_h) = self.view.line_yrange(&iter);
        let sub = if line_h > 0 {
            ((vis.y() - line_y) as f64 / line_h as f64).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let exact_line = iter.line() as f64 + 1.0 + sub;
        self.preview.scroll_to_line(exact_line, fraction);
    }

    fn wire_zoom_wheel(self: &Rc<Self>, widget: &impl IsA<gtk::Widget>) {
        let controller = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
        controller.set_propagation_phase(gtk::PropagationPhase::Capture);
        let s = self.clone();
        controller.connect_scroll(move |ctl, _dx, dy| {
            let control = ctl.current_event().is_some_and(|ev| {
                ev.modifier_state()
                    .contains(gdk::ModifierType::CONTROL_MASK)
            });
            if !control {
                return glib::Propagation::Proceed;
            }
            let changed = if dy < 0.0 {
                s.zoom.step(1)
            } else if dy > 0.0 {
                s.zoom.step(-1)
            } else {
                false
            };
            if changed {
                s.after_zoom();
            }
            glib::Propagation::Stop
        });
        widget.as_ref().add_controller(controller);
    }

    fn wire_drag_and_drop(self: &Rc<Self>) {
        let drop = gtk::DropTarget::new(gdk::FileList::static_type(), gdk::DragAction::COPY);
        let s = self.clone();
        drop.connect_drop(move |_, value, _, _| {
            let Ok(list) = value.get::<gdk::FileList>() else {
                return false;
            };
            let Some(path) = list.files().into_iter().find_map(|f| f.path()) else {
                return false;
            };
            s.confirm_unsaved_then(move |w| w.load_path(path));
            true
        });
        self.window.add_controller(drop);
    }

    fn wire_close(self: &Rc<Self>) {
        let s = self.clone();
        self.window.connect_close_request(move |_| {
            if !s.closing.get() && s.buffer.is_modified() {
                s.confirm_unsaved_then(|w| {
                    w.closing.set(true);
                    w.window.close();
                });
                return glib::Propagation::Stop;
            }
            s.watcher.clear();
            s.persist();
            glib::Propagation::Proceed
        });
    }

    // ------------------------------------------------------------- Dokumente

    /// Fragt bei ungespeicherten Änderungen mit „Abbrechen / Verwerfen / Speichern" nach.
    fn confirm_unsaved_then(self: &Rc<Self>, next: impl FnOnce(&Rc<Self>) + 'static) {
        if !self.buffer.is_modified() {
            next(self);
            return;
        }

        let dialog = gtk::AlertDialog::builder()
            .message("Nicht gespeicherte Änderungen")
            .detail(format!(
                "Möchten Sie die Änderungen in „{}“ vor dem Fortfahren speichern?",
                self.suggested_name()
            ))
            .modal(true)
            .build();
        dialog.set_buttons(&["Abbrechen", "Verwerfen", "Speichern"]);
        dialog.set_cancel_button(0);
        dialog.set_default_button(2);

        let s = self.clone();
        let next = RefCell::new(Some(next));
        dialog.choose(
            Some(&self.window),
            gio::Cancellable::NONE,
            move |res| match res {
                Ok(1) => {
                    if let Some(cb) = next.borrow_mut().take() {
                        cb(&s);
                    }
                }
                Ok(2) => {
                    if let Some(cb) = next.borrow_mut().take() {
                        let s2 = s.clone();
                        s.save(false, Some(Box::new(move || cb(&s2))));
                    }
                }
                _ => {}
            },
        );
    }

    fn open_dialog(self: &Rc<Self>) {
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

    fn load_path(self: &Rc<Self>, path: PathBuf) {
        let target = path.clone();
        let s = self.clone();
        read_file_async(target, move |result| match result {
            Ok(text) => {
                s.set_text(&text, true);
                s.preview.set_base_uri(base_uri(&path));
                mark_recent(&path);
                *s.path.borrow_mut() = Some(path.clone());
                s.install_watcher(&path);
                s.update_chrome();
                s.update_status();
            }
            Err(error) => s.show_error(
                &format!("Konnte {} nicht öffnen", path.display()),
                &error.to_string(),
            ),
        });
    }

    fn install_watcher(self: &Rc<Self>, path: &std::path::Path) {
        let weak = Rc::downgrade(self);
        self.watcher.watch(path, move |changed_path| {
            let Some(s) = weak.upgrade() else {
                return;
            };
            // Eigene ungespeicherte Änderungen niemals stillschweigend überschreiben.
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

    fn set_text(&self, text: &str, reset_cursor: bool) {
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

    fn current_text(&self) -> String {
        self.buffer
            .text(&self.buffer.start_iter(), &self.buffer.end_iter(), true)
            .to_string()
    }

    fn new_document(self: &Rc<Self>) {
        self.confirm_unsaved_then(|s| s.reset());
    }

    fn reset(self: &Rc<Self>) {
        self.watcher.clear();
        self.set_text("", true);
        *self.path.borrow_mut() = None;
        self.preview.set_base_uri(None);
        self.set_view_mode(ViewMode::Editor, false);
        self.update_chrome();
        self.update_status();
    }

    fn save(self: &Rc<Self>, save_as: bool, after_save: Option<Box<dyn FnOnce()>>) {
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

    fn write_to(self: &Rc<Self>, path: PathBuf, after_save: Option<Box<dyn FnOnce()>>) {
        let data = self.current_text().into_bytes();
        let target = path.clone();
        let s = self.clone();
        write_file_async(target, data, move |result| match result {
            Ok(()) => {
                s.preview.set_base_uri(base_uri(&path));
                mark_recent(&path);
                *s.path.borrow_mut() = Some(path.clone());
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

    fn suggested_name(&self) -> String {
        self.path
            .borrow()
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "Unbenannt.md".to_string())
    }

    // ------------------------------------------------------------- Vorschau

    fn schedule_preview(self: &Rc<Self>) {
        if self.preview_pending.replace(true) {
            return;
        }
        let s = self.clone();
        glib::timeout_add_local_once(Duration::from_millis(16), move || {
            s.preview_pending.set(false);
            s.refresh_preview();
            s.update_status();
        });
    }

    fn refresh_preview(&self) {
        let chars = self.buffer.char_count() as usize;
        if chars > PREVIEW_LIMIT_CHARS {
            self.toc_button.set_visible(false);
            if self.preview_scroller.is_visible() {
                self.preview.set_notice(
                    "Vorschau für sehr große Dokumente deaktiviert (über 3 Mio. Zeichen).",
                );
            }
            return;
        }

        let text = self.current_text();
        if self.preview_scroller.is_visible() {
            self.preview.set_markdown(&text);
        } else {
            self.preview.update_headings_only(&text);
        }
        let has_headings = !self.preview.headings().is_empty();
        self.toc_button.set_visible(has_headings);
    }

    // ----------------------------------------------------- Suchen & Ersetzen

    fn show_search(self: &Rc<Self>, with_replace: bool) {
        // Ersetzen verändert den Quelltext -> bei Bedarf geteilte Ansicht öffnen.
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

    fn hide_search(&self) {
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

    fn apply_search_text(&self) {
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

    fn update_editor_match_label(&self) {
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

    fn set_match_count_text(&self, count: Option<i32>) {
        let label = match count {
            None => String::new(),
            Some(0) => "keine Treffer".to_string(),
            Some(1) => "1 Treffer".to_string(),
            Some(n) => format!("{n} Treffer"),
        };
        self.match_label.set_text(&label);
    }

    fn find_step(&self, forward: bool) {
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

        // Vom Ende (vorwärts) bzw. Anfang (rückwärts) der aktuellen Auswahl weitersuchen.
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

    fn replace_current(&self) {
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

    fn replace_all(&self) {
        if !self.mode.get().shows_editor() {
            return;
        }
        let replacement = self.replace_entry.text().to_string();
        if self.search_context.replace_all(&replacement).is_ok() {
            self.update_editor_match_label();
        }
    }

    // --------------------------------------------------- Popover & Drei-Punkte-Menü

    fn refresh_open_popover(self: &Rc<Self>) {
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

    fn build_menu(self: &Rc<Self>) {
        let list = &self.menu_list;
        while let Some(child) = list.first_child() {
            list.remove(&child);
        }

        // Werkzeugzeile: Zoom links, Design-Umschalter rechts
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

        // Schnellschalter: Volle Seitenbreite & GPU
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
        list.append(&switch_row(
            "GPU-Beschleunigung",
            &gpu_tooltip,
            &gpu_switch,
        ));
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

    fn menu_entry(self: &Rc<Self>, label: &str, accel: &str, action: &str) -> gtk::Button {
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

    // ------------------------------------------------------------- Status & Persistenz

    fn after_zoom(&self) {
        self.preview.set_zoom(self.zoom.percent());
        self.update_status();
        let mut settings = self.settings.borrow_mut();
        settings.zoom = self.zoom.level();
        settings.save();
    }

    fn flash_status(self: &Rc<Self>, message: &str) {
        *self.status_flash.borrow_mut() = Some(message.to_string());
        self.update_status();
        let s = self.clone();
        glib::timeout_add_local_once(Duration::from_millis(2800), move || {
            *s.status_flash.borrow_mut() = None;
            s.update_status();
        });
    }

    fn update_status(&self) {
        let left_text = if let Some(flash) = self.status_flash.borrow().as_ref() {
            flash.clone()
        } else {
            self.path
                .borrow()
                .as_ref()
                .map(|p| p.display().to_string())
                .unwrap_or_else(|| "Neues Dokument".to_string())
        };
        self.status_path.set_text(&left_text);

        let stats = DocStats::compute(&self.current_text());
        let zoom = self.zoom.percent();
        let read_str = if stats.words == 0 {
            "0 Wörter".to_string()
        } else {
            format!(
                "{} Wörter · ~{} Min. Lesezeit",
                stats.words, stats.reading_minutes
            )
        };
        let width_badge = if self.preview.is_full_width() && self.mode.get().shows_preview() {
            " · Volle Breite"
        } else {
            ""
        };
        self.status_stats.set_text(&format!(
            "{} Zeilen · {read_str} · {zoom} %{width_badge}",
            stats.lines
        ));
        self.zoom_button.borrow().set_label(&format!("{zoom} %"));
    }

    fn show_error(&self, message: &str, detail: &str) {
        let dialog = gtk::AlertDialog::builder()
            .message(message)
            .detail(detail)
            .modal(true)
            .build();
        dialog.set_buttons(&["OK"]);
        dialog.show(Some(&self.window));
    }

    fn persist(&self) {
        let mut settings = self.settings.borrow_mut();
        settings.zoom = self.zoom.level();
        settings.view = self.mode.get();
        settings.theme = self.theme_mode.get();
        settings.full_width = self.preview.is_full_width();
        if !self.window.is_fullscreen() && !self.window.is_maximized() {
            settings.width = self.window.width().max(480);
            settings.height = self.window.height().max(360);
        }
        if self.mode.get() == ViewMode::Split {
            settings.paned = self.paned.position().max(180);
        } else {
            settings.paned = self.saved_paned.get().max(180);
        }
        settings.save();
    }
}

// ------------------------------------------------------------- Hilfsfunktionen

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

fn set_prefer_dark(settings: &gtk::Settings, dark: bool) {
    if settings.is_gtk_application_prefer_dark_theme() != dark {
        settings.set_gtk_application_prefer_dark_theme(dark);
    }
}

fn set_theme_name(settings: &gtk::Settings, name: Option<&str>) {
    let current = settings.gtk_theme_name().map(|v| v.to_string());
    if current.as_deref() != name {
        settings.set_gtk_theme_name(name);
    }
}

fn fallback_theme(want_dark: bool) -> Option<&'static str> {
    let candidates: [&'static str; 2] = if want_dark {
        ["Mint-Y-Dark", "Adwaita-dark"]
    } else {
        ["Mint-Y", "Adwaita"]
    };
    candidates.into_iter().find(|name| theme_exists(name))
}

fn theme_exists(name: &str) -> bool {
    let mut roots: Vec<PathBuf> = Vec::new();
    if let Some(data) = std::env::var_os("XDG_DATA_HOME") {
        roots.push(PathBuf::from(data).join("themes"));
    }
    if let Some(home) = std::env::var_os("HOME") {
        roots.push(PathBuf::from(&home).join(".local/share/themes"));
        roots.push(PathBuf::from(home).join(".themes"));
    }
    roots.push(PathBuf::from("/usr/share/themes"));
    roots.iter().any(|root| root.join(name).is_dir())
}
