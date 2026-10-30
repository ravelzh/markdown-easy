//! Fenster, Aktionen und Dokument-Lebenszyklus.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::{self, TryRecvError};
use std::time::Duration;

use gtk::glib::variant::ToVariant;
use gtk::prelude::*;
use gtk::{gdk, gio, glib, pango};
use sourceview5::prelude::*;

use crate::preview::PREVIEW_LIMIT_CHARS;
use crate::settings::{Settings, ThemeMode, ViewMode};
use crate::theme;
use crate::viewer::Viewer;
use crate::zoom::Zoom;

struct Doc {
    path: Option<PathBuf>,
}

pub struct Editor {
    window: gtk::ApplicationWindow,
    title: gtk::Label,
    status_path: gtk::Label,
    status_stats: gtk::Label,
    buffer: sourceview5::Buffer,
    view: sourceview5::View,
    editor_scroller: gtk::ScrolledWindow,
    preview_scroller: gtk::ScrolledWindow,
    viewer: Viewer,
    mode_buttons: Vec<gtk::ToggleButton>,
    menu_button: gtk::MenuButton,
    menu_popover: gtk::Popover,
    menu_list: gtk::Box,
    theme_buttons: RefCell<Vec<gtk::ToggleButton>>,
    search_bar: gtk::Box,
    replace_row: gtk::Box,
    search_entry: gtk::SearchEntry,
    replace_entry: gtk::Entry,
    search_toggle: gtk::ToggleButton,
    match_label: gtk::Label,
    zoom_button: RefCell<gtk::Button>,
    open_popover: gtk::Popover,
    open_list: gtk::Box,
    search_settings: sourceview5::SearchSettings,
    search_context: sourceview5::SearchContext,
    paned: gtk::Paned,
    zoom: Zoom,
    settings: RefCell<Settings>,
    doc: RefCell<Doc>,
    mode: Cell<ViewMode>,
    theme_mode: Cell<ThemeMode>,
    original_theme_name: RefCell<Option<String>>,
    original_prefer_dark: Cell<bool>,
    saved_paned: Cell<i32>,
    preview_pending: Cell<bool>,
    closing: Cell<bool>,
}

pub fn present(app: &gtk::Application, path: Option<PathBuf>) {
    let editor = Editor::build(app);
    match path {
        Some(path) => editor.load_path(path),
        None => {
            // Leeres Dokument: ohne Editor gäbe es nichts zu sehen.
            editor.set_view_mode(ViewMode::Editor, false);
            editor.schedule_preview();
        }
    }
    editor.window.present();
}

impl Editor {
    fn build(app: &gtk::Application) -> Rc<Self> {
        let settings = Settings::load();

        // --- Quelldokument ---------------------------------------------------
        let buffer = sourceview5::Buffer::new(None::<&gtk::TextTagTable>);
        if let Some(language) = sourceview5::LanguageManager::default().language("markdown") {
            buffer.set_language(Some(&language));
        }
        buffer.set_highlight_syntax(true);
        // Speicherdeckel: Undo-Historie ist der größte versteckte Speicherfresser.
        buffer.set_max_undo_levels(1000);

        let view = sourceview5::View::with_buffer(&buffer);
        view.set_monospace(true);
        view.set_wrap_mode(gtk::WrapMode::Word);
        view.set_highlight_current_line(true);
        view.set_auto_indent(true);
        view.set_smart_backspace(true);
        view.set_tab_width(4);
        view.set_insert_spaces_instead_of_tabs(true);
        view.set_top_margin(16);
        view.set_bottom_margin(16);
        view.set_left_margin(20);
        view.set_right_margin(20);

        let editor_scroller = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vexpand(true)
            .hexpand(true)
            .child(&view)
            .build();

        // --- Vorschau --------------------------------------------------------
        let viewer = Viewer::new(settings.renderer, theme::dark());
        let preview_scroller = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vexpand(true)
            .hexpand(true)
            .child(&viewer.widget())
            .build();
        preview_scroller.add_css_class("preview-pane");

        let paned = gtk::Paned::builder()
            .orientation(gtk::Orientation::Horizontal)
            .wide_handle(true)
            .shrink_start_child(false)
            .shrink_end_child(false)
            .start_child(&editor_scroller)
            .end_child(&preview_scroller)
            .build();
        paned.set_position(settings.paned);

        // --- Suche und Ersetzen ----------------------------------------------
        let search_settings = sourceview5::SearchSettings::new();
        search_settings.set_wrap_around(true);
        let search_context = sourceview5::SearchContext::new(&buffer, Some(&search_settings));
        search_context.set_highlight(true);

        let search_entry = gtk::SearchEntry::builder()
            .placeholder_text("Suchen…")
            .width_chars(28)
            .hexpand(true)
            .build();

        let match_label = gtk::Label::new(None);
        match_label.add_css_class("match-count");

        let prev_button = gtk::Button::builder()
            .icon_name("go-up-symbolic")
            .tooltip_text("Vorheriger Treffer")
            .build();
        prev_button.set_action_name(Some("win.search-prev"));

        let next_button = gtk::Button::builder()
            .icon_name("go-down-symbolic")
            .tooltip_text("Nächster Treffer")
            .build();
        next_button.set_action_name(Some("win.search-next"));

        let close_button = gtk::Button::builder()
            .icon_name("window-close-symbolic")
            .tooltip_text("Suche schließen (Esc)")
            .build();
        close_button.set_action_name(Some("win.search-close"));

        let search_row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        search_row.append(&search_entry);
        search_row.append(&match_label);
        search_row.append(&prev_button);
        search_row.append(&next_button);
        search_row.append(&close_button);

        let replace_entry = gtk::Entry::builder()
            .placeholder_text("Ersetzen…")
            .hexpand(true)
            .build();
        let replace_button = gtk::Button::with_label("Ersetzen");
        replace_button.set_action_name(Some("win.replace"));
        let replace_row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        replace_row.append(&replace_entry);
        replace_row.append(&replace_button);
        replace_row.set_visible(false);

        let search_bar = gtk::Box::new(gtk::Orientation::Vertical, 4);
        search_bar.add_css_class("search-bar");
        search_bar.set_visible(false);
        search_bar.append(&search_row);
        search_bar.append(&replace_row);

        // --- Kopfleiste (flach, an Apostrophe angelehnt) ---------------------
        let header = gtk::HeaderBar::new();
        header.add_css_class("flat");

        let new_button = gtk::Button::builder()
            .icon_name("document-new-symbolic")
            .tooltip_text("Neues Dokument (Ctrl+N)")
            .build();
        new_button.set_action_name(Some("win.new"));
        header.pack_start(&new_button);

        // Öffnen mit Zuletzt-Liste
        let open_list = gtk::Box::new(gtk::Orientation::Vertical, 2);
        open_list.set_margin_top(8);
        open_list.set_margin_bottom(8);
        open_list.set_margin_start(8);
        open_list.set_margin_end(8);
        let open_popover = gtk::Popover::new();
        open_popover.set_child(Some(&open_list));
        let open_button = gtk::MenuButton::builder()
            .label("Öffnen")
            .tooltip_text("Öffnen (Ctrl+O)")
            .always_show_arrow(true)
            .popover(&open_popover)
            .build();
        header.pack_start(&open_button);

        // Speichern + Speichern unter
        let save_button = gtk::Button::builder()
            .label("Speichern")
            .tooltip_text("Speichern (Ctrl+S)")
            .build();
        save_button.set_action_name(Some("win.save"));

        let save_as_model = gio::Menu::new();
        save_as_model.append(Some("Speichern unter…"), Some("win.save-as"));
        let save_as_button = gtk::MenuButton::builder()
            .icon_name("pan-down-symbolic")
            .tooltip_text("Speichern unter…")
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

        // Umschalter: Editor / Beide / Ansicht
        let mode_box = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        mode_box.add_css_class("linked");
        mode_box.set_tooltip_text(Some("Ansicht (F9 schaltet durch)"));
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

        // Menü: eigenes Popover mit Widgets (wie Apostrophe) – nur so lassen sich
        // Icons und ein Design-Umschalter sauber darstellen.
        let menu_list = gtk::Box::new(gtk::Orientation::Vertical, 1);
        menu_list.set_width_request(304);
        menu_list.set_margin_top(10);
        menu_list.set_margin_bottom(10);
        menu_list.set_margin_start(10);
        menu_list.set_margin_end(10);
        let menu_popover = gtk::Popover::new();
        menu_popover.set_child(Some(&menu_list));

        let menu_button = gtk::MenuButton::builder()
            .icon_name("open-menu-symbolic")
            .tooltip_text("Menü (F10)")
            .popover(&menu_popover)
            .build();

        let search_toggle = gtk::ToggleButton::builder()
            .icon_name("system-search-symbolic")
            .tooltip_text("Suchen und Ersetzen (Ctrl+F)")
            .build();

        header.pack_end(&menu_button);
        header.pack_end(&search_toggle);
        header.pack_end(&mode_box);
        // --- Statusleiste ----------------------------------------------------
        let statusbar = gtk::Box::new(gtk::Orientation::Horizontal, 8);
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

        // --- Zoom ------------------------------------------------------------
        let zoom = Zoom::new(settings.zoom);
        zoom.attach(&view, "zoom-editor", 14.5);
        // Der Zoom der Vorschau läuft im Viewer (CSS bzw. WebKit-Faktor).

        let initial_view = settings.view;
        let initial_theme = settings.theme;
        let saved_paned = settings.paned;
        let original_theme_name = gtk::Settings::default()
            .and_then(|settings| settings.gtk_theme_name())
            .map(|name| name.to_string());
        let original_prefer_dark = gtk::Settings::default()
            .map(|settings| settings.is_gtk_application_prefer_dark_theme())
            .unwrap_or(false);

        let editor = Rc::new(Editor {
            window,
            title,
            status_path,
            status_stats,
            buffer,
            view,
            editor_scroller,
            preview_scroller,
            viewer,
            mode_buttons,
            menu_button,
            menu_popover,
            menu_list,
            theme_buttons: RefCell::new(Vec::new()),
            search_bar,
            replace_row,
            search_entry,
            replace_entry,
            search_toggle,
            match_label,
            zoom_button: RefCell::new(gtk::Button::new()),
            open_popover,
            open_list,
            search_settings,
            search_context,
            paned,
            zoom,
            settings: RefCell::new(settings),
            doc: RefCell::new(Doc { path: None }),
            mode: Cell::new(initial_view),
            theme_mode: Cell::new(initial_theme),
            original_theme_name: RefCell::new(original_theme_name),
            original_prefer_dark: Cell::new(original_prefer_dark),
            saved_paned: Cell::new(saved_paned),
            preview_pending: Cell::new(false),
            closing: Cell::new(false),
        });

        editor.wire_actions();
        editor.wire_events();
        editor.build_menu();
        editor.apply_gtk_theme(initial_theme);
        editor.viewer.set_zoom(editor.zoom.percent());
        editor.viewer.set_gpu(editor.settings.borrow().gpu);
        editor.refresh_scheme();
        editor.set_view_mode(initial_view, false);
        editor.update_title();
        editor.update_status();
        editor
    }

    // ------------------------------------------------------------- Aktionen

    fn wire_actions(self: &Rc<Self>) {
        let action = gio::SimpleAction::new("new", None);
        {
            let s = self.clone();
            action.connect_activate(move |_, _| s.new_document());
        }
        self.window.add_action(&action);

        let action = gio::SimpleAction::new("open", None);
        {
            let s = self.clone();
            action.connect_activate(move |_, _| s.open_dialog());
        }
        self.window.add_action(&action);

        let action = gio::SimpleAction::new("save", None);
        {
            let s = self.clone();
            action.connect_activate(move |_, _| s.save(false));
        }
        self.window.add_action(&action);

        let action = gio::SimpleAction::new("save-as", None);
        {
            let s = self.clone();
            action.connect_activate(move |_, _| s.save(true));
        }
        self.window.add_action(&action);

        let action = gio::SimpleAction::new("zoom-in", None);
        {
            let s = self.clone();
            action.connect_activate(move |_, _| {
                if s.zoom.step(1) {
                    s.after_zoom();
                }
            });
        }
        self.window.add_action(&action);

        let action = gio::SimpleAction::new("zoom-out", None);
        {
            let s = self.clone();
            action.connect_activate(move |_, _| {
                if s.zoom.step(-1) {
                    s.after_zoom();
                }
            });
        }
        self.window.add_action(&action);

        let action = gio::SimpleAction::new("zoom-reset", None);
        {
            let s = self.clone();
            action.connect_activate(move |_, _| {
                if s.zoom.reset() {
                    s.after_zoom();
                }
            });
        }
        self.window.add_action(&action);

        // Ansicht: zustandsbehaftet, damit das Menü die aktive Zeile markiert.
        // Ohne Parameter (F9) wird durchgeschaltet.
        let initial_view = self.mode.get().as_str();
        let action = gio::SimpleAction::new_stateful(
            "view-mode",
            Some(glib::VariantTy::STRING),
            &initial_view.to_variant(),
        );
        {
            let s = self.clone();
            action.connect_activate(move |action, parameter| {
                let mode = match parameter.and_then(|value| value.get::<String>()) {
                    Some(value) => match ViewMode::parse(&value) {
                        Some(mode) => mode,
                        None => return,
                    },
                    None => s.mode.get().next(),
                };
                action.set_state(&mode.as_str().to_variant());
                s.set_view_mode(mode, true);
            });
        }
        self.window.add_action(&action);

        let initial_theme = self.theme_mode.get().as_str();
        let action = gio::SimpleAction::new_stateful(
            "theme-mode",
            Some(glib::VariantTy::STRING),
            &initial_theme.to_variant(),
        );
        {
            let s = self.clone();
            action.connect_activate(move |action, parameter| {
                let Some(value) = parameter.and_then(|value| value.get::<String>()) else {
                    return;
                };
                let Some(mode) = ThemeMode::parse(&value) else {
                    return;
                };
                action.set_state(&mode.as_str().to_variant());
                s.set_theme_mode(mode);
            });
        }
        self.window.add_action(&action);

        for (name, mode) in [
            ("view-editor", ViewMode::Editor),
            ("view-split", ViewMode::Split),
            ("view-viewer", ViewMode::Viewer),
        ] {
            let action = gio::SimpleAction::new(name, None);
            let s = self.clone();
            action.connect_activate(move |_, _| s.set_view_mode(mode, true));
            self.window.add_action(&action);
        }

        let action = gio::SimpleAction::new("theme-cycle", None);
        {
            let s = self.clone();
            action.connect_activate(move |_, _| {
                let next = match s.theme_mode.get() {
                    ThemeMode::System => ThemeMode::Dark,
                    ThemeMode::Dark => ThemeMode::Light,
                    ThemeMode::Light => ThemeMode::System,
                };
                s.set_theme_mode(next);
            });
        }
        self.window.add_action(&action);

        for (name, with_replace) in [("find", false), ("find-replace", true)] {
            let action = gio::SimpleAction::new(name, None);
            let s = self.clone();
            action.connect_activate(move |_, _| s.show_search(with_replace));
            self.window.add_action(&action);
        }

        for (name, forward) in [("search-next", true), ("search-prev", false)] {
            let action = gio::SimpleAction::new(name, None);
            let s = self.clone();
            action.connect_activate(move |_, _| s.find_step(forward));
            self.window.add_action(&action);
        }

        let action = gio::SimpleAction::new("search-close", None);
        {
            let s = self.clone();
            action.connect_activate(move |_, _| s.hide_search());
        }
        self.window.add_action(&action);

        let action = gio::SimpleAction::new("replace", None);
        {
            let s = self.clone();
            action.connect_activate(move |_, _| s.replace_current());
        }
        self.window.add_action(&action);

        let action = gio::SimpleAction::new("toggle-focus", None);
        {
            let s = self.clone();
            action.connect_activate(move |_, _| {
                if s.window.is_fullscreen() {
                    s.window.unfullscreen();
                } else {
                    s.window.fullscreen();
                }
            });
        }
        self.window.add_action(&action);

        let action = gio::SimpleAction::new("menu", None);
        {
            let s = self.clone();
            action.connect_activate(move |_, _| {
                s.menu_button.popup();
                if std::env::var_os("MARKDOWN_EASY_DEBUG").is_some() {
                    eprintln!(
                        "[menu] popup: sichtbar={} parent={} kinder={}",
                        s.menu_popover.is_visible(),
                        s.menu_popover.parent().is_some(),
                        s.menu_popover.child().is_some()
                    );
                }
            });
        }
        self.window.add_action(&action);

        let action = gio::SimpleAction::new("quit", None);
        {
            let s = self.clone();
            action.connect_activate(move |_, _| s.window.close());
        }
        self.window.add_action(&action);
    }

    fn wire_events(self: &Rc<Self>) {
        let s = self.clone();
        self.buffer.connect_changed(move |_| {
            s.schedule_preview();
        });

        let s = self.clone();
        self.buffer
            .connect_modified_changed(move |_| s.update_title());

        for (index, button) in self.mode_buttons.iter().enumerate() {
            let s = self.clone();
            let mode = ViewMode::ALL[index];
            button.connect_toggled(move |button| {
                if button.is_active() && s.mode.get() != mode {
                    s.set_view_mode(mode, true);
                }
            });
        }

        // Nur im Split-Modus ist die Trennposition eine echte Einstellung.
        let s = self.clone();
        self.paned.connect_position_notify(move |paned| {
            if s.mode.get() == ViewMode::Split {
                s.saved_paned.set(paned.position().max(160));
            }
        });

        self.wire_scroll_sync();
        self.wire_zoom_wheel(&self.view);
        self.wire_zoom_wheel(&self.viewer.widget());
        self.wire_close();

        // Suche
        let s = self.clone();
        self.search_toggle.connect_toggled(move |button| {
            if button.is_active() {
                s.show_search(false);
            } else {
                s.hide_search();
            }
        });

        let s = self.clone();
        self.search_entry
            .connect_search_changed(move |_| s.apply_search_text());

        let s = self.clone();
        self.search_entry
            .connect_activate(move |_| s.find_step(true));

        let s = self.clone();
        self.search_entry
            .connect_stop_search(move |_| s.hide_search());

        let s = self.clone();
        self.replace_entry
            .connect_activate(move |_| s.replace_current());

        // Trefferzahl wird asynchron berechnet: Property-Änderung nachziehen.
        let s = self.clone();
        self.search_context
            .connect_occurrences_count_notify(move |_| s.update_match_label());

        // „Öffnen“-Popover: Zuletzt-Liste bei jedem Öffnen neu aufbauen.
        let s = self.clone();
        self.open_popover
            .connect_show(move |_| s.refresh_open_popover());

        // Theme-Wechsel zur Laufzeit übernehmen (hell <-> dunkel, Theme-Editor).
        let s = self.clone();
        theme::watch(move || s.refresh_scheme());

        // Nach dem ersten Map ist der Style aufgelöst: Farben nachziehen.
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

    /// Ansicht umschalten. `persist` steuert, ob die Wahl gespeichert wird
    /// (beim Start mit leerem Dokument nicht, damit die Vorgabe erhalten bleibt).
    fn set_view_mode(self: &Rc<Self>, mode: ViewMode, persist: bool) {
        self.mode.set(mode);
        if persist {
            self.settings.borrow_mut().view = mode;
        }

        self.editor_scroller.set_visible(mode.shows_editor());
        self.preview_scroller.set_visible(mode.shows_preview());
        if mode == ViewMode::Split {
            self.paned.set_position(self.saved_paned.get());
        }
        for (index, button) in self.mode_buttons.iter().enumerate() {
            button.set_active(index == mode.index());
        }
        if let Some(action) = self
            .window
            .lookup_action("view-mode")
            .and_then(|action| action.downcast::<gio::SimpleAction>().ok())
        {
            action.set_state(&mode.as_str().to_variant());
        }
        if mode.shows_preview() {
            self.viewer.fit_width();
            self.schedule_preview();
        }
        if mode.shows_editor() {
            self.view.grab_focus();
        } else {
            self.viewer.widget().grab_focus();
        }
    }

    fn set_gpu(self: &Rc<Self>, enabled: bool) {
        {
            let mut settings = self.settings.borrow_mut();
            settings.gpu = enabled;
            settings.save();
        }
        self.viewer.set_gpu(enabled);
        if std::env::var_os("MARKDOWN_EASY_DEBUG").is_some() {
            eprintln!(
                "[gpu] Beschleunigung {}",
                if enabled {
                    "an"
                } else {
                    "aus (GTK-Renderer erst nach Neustart)"
                }
            );
        }
    }

    fn set_theme_mode(self: &Rc<Self>, mode: ThemeMode) {
        self.theme_mode.set(mode);
        for (index, button) in self.theme_buttons.borrow().iter().enumerate() {
            button.set_active(ThemeMode::ALL[index] == mode);
        }
        if let Some(action) = self
            .window
            .lookup_action("theme-mode")
            .and_then(|action| action.downcast::<gio::SimpleAction>().ok())
        {
            action.set_state(&mode.as_str().to_variant());
        }
        {
            let mut settings = self.settings.borrow_mut();
            settings.theme = mode;
            settings.save();
        }
        self.apply_gtk_theme(mode);
        self.verify_gtk_theme();
    }

    /// Theme-Name und Prefer-Dark so setzen, wie es der Modus verlangt.
    /// Nur bei echten Änderungen, damit der Theme-Watcher nicht oszilliert.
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

    /// Prüfen, ob der Wunsch wirklich erreicht wurde: viele Themes haben keine
    /// zweite Variante (RavelOS-HUD-Phosphor ist auch ohne Prefer-Dark dunkel).
    /// Läuft im Idle, weil GTK den Stil erst dann neu auflöst.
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

    /// Syntax-Schema und Vorschau-Palette an den (ggf. erzwungenen) Modus anpassen.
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
            // Basis-Palette des Schemas: die Vorschau übernimmt sie, damit
            // beide Spalten identisch aussehen (kein sichtbarer Bruch).
            if let Some(style) = scheme.style("text") {
                background = style.background().map(|color| color.to_string());
                foreground = style.foreground().map(|color| color.to_string());
            }
        }
        self.viewer
            .set_theme(dark, background.as_deref(), foreground.as_deref());

        if std::env::var_os("MARKDOWN_EASY_DEBUG").is_some() {
            eprintln!(
                "[theme] mode={:?} dark={dark} scheme={scheme_id} bg={background:?} fg={foreground:?}",
                self.theme_mode.get()
            );
        }
    }

    /// Welche Backends laufen? Nur mit MARKDOWN_EASY_DEBUG=1.
    fn log_backends(&self) {
        if std::env::var_os("MARKDOWN_EASY_DEBUG").is_none() {
            return;
        }
        let display = gtk::gdk::Display::default();
        let backend = display
            .as_ref()
            .map(|display| display.name().to_string())
            .unwrap_or_default();
        let renderer = self
            .window
            .native()
            .and_then(|native| native.renderer())
            .map(|renderer| renderer.type_().name().to_string())
            .unwrap_or_else(|| "unbekannt".to_string());
        eprintln!(
            "[gpu] Display={backend} GSK-Renderer={renderer} Vorschau={}",
            if self.viewer.is_web() {
                "WebKit"
            } else {
                "nativ"
            }
        );
    }

    /// Grober, aber billiger Scroll-Gleichlauf: Anteil statt Zeilennummer.
    fn wire_scroll_sync(self: &Rc<Self>) {
        let s = self.clone();
        let editor_adj = self.editor_scroller.vadjustment();
        editor_adj.connect_value_changed(move |adj| {
            if !s.preview_scroller.is_visible() {
                return;
            }
            let span = (adj.upper() - adj.page_size()).max(0.0);
            if span <= 0.0 {
                return;
            }
            let fraction = ((adj.value() - adj.lower()) / span).clamp(0.0, 1.0);

            if s.viewer.is_web() {
                s.viewer.scroll_fraction(fraction);
                return;
            }
            let preview_adj = s.preview_scroller.vadjustment();
            let preview_span = (preview_adj.upper() - preview_adj.page_size()).max(0.0);
            preview_adj.set_value(preview_adj.lower() + fraction * preview_span);
        });
    }

    fn wire_zoom_wheel(self: &Rc<Self>, widget: &impl IsA<gtk::Widget>) {
        let controller = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
        let s = self.clone();
        controller.connect_scroll(move |controller, _dx, dy| {
            let control = controller
                .current_event()
                .map(|event| {
                    event
                        .modifier_state()
                        .contains(gdk::ModifierType::CONTROL_MASK)
                })
                .unwrap_or(false);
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

    fn wire_close(self: &Rc<Self>) {
        let s = self.clone();
        self.window.connect_close_request(move |_| {
            if !s.closing.get() && s.buffer.is_modified() {
                let s2 = s.clone();
                confirm(
                    &s.window,
                    "Nicht gespeicherte Änderungen",
                    "Das Dokument enthält ungespeicherte Änderungen.",
                    "Verwerfen",
                    move || {
                        s2.closing.set(true);
                        s2.window.close();
                    },
                );
                return glib::Propagation::Stop;
            }
            s.persist();
            glib::Propagation::Proceed
        });
    }

    // ----------------------------------------------------------- Dokumente

    fn open_dialog(self: &Rc<Self>) {
        let dialog = gtk::FileDialog::builder()
            .title("Markdown-Datei öffnen")
            .build();

        let filters = gio::ListStore::new::<gtk::FileFilter>();
        let markdown = gtk::FileFilter::new();
        markdown.set_name(Some("Markdown & Text"));
        for pattern in ["*.md", "*.markdown", "*.mdown", "*.txt"] {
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
                    Some(path) => s.load_path(path),
                    None => s.show_error(
                        "Nicht unterstützt",
                        "Nur lokale Dateien werden unterstützt.",
                    ),
                }
            }
        });
    }

    fn load_path(self: &Rc<Self>, path: PathBuf) {
        let target = path.clone();
        let s = self.clone();
        off_thread(
            move || {
                std::fs::read(&target).map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
            },
            move |result| match result {
                Ok(text) => {
                    s.set_text(&text);
                    s.viewer.set_base_uri(base_uri(&path));
                    mark_recent(&path);
                    s.doc.borrow_mut().path = Some(path.clone());
                    s.update_title();
                    s.update_status();
                }
                Err(error) => s.show_error(
                    &format!("Konnte {} nicht öffnen", path.display()),
                    &error.to_string(),
                ),
            },
        );
    }

    fn set_text(&self, text: &str) {
        self.buffer.set_text(text);
        self.buffer.set_modified(false);
        // Undo-Stack des alten Dokuments verwerfen, sonst hält er den Speicher.
        self.buffer.set_enable_undo(false);
        self.buffer.set_enable_undo(true);
        self.buffer.place_cursor(&self.buffer.start_iter());
    }

    fn current_text(&self) -> String {
        self.buffer
            .text(&self.buffer.start_iter(), &self.buffer.end_iter(), true)
            .to_string()
    }

    fn new_document(self: &Rc<Self>) {
        if self.buffer.is_modified() {
            let s = self.clone();
            confirm(
                &self.window,
                "Nicht gespeicherte Änderungen",
                "Neues Dokument beginnen und Änderungen verwerfen?",
                "Verwerfen",
                move || s.reset(),
            );
        } else {
            self.reset();
        }
    }

    fn reset(self: &Rc<Self>) {
        self.set_text("");
        self.doc.borrow_mut().path = None;
        self.update_title();
        self.update_status();
        self.set_view_mode(ViewMode::Editor, false);
    }

    fn save(self: &Rc<Self>, save_as: bool) {
        let existing = self.doc.borrow().path.clone();
        match (existing, save_as) {
            (Some(path), false) => self.write_to(path),
            _ => {
                let dialog = gtk::FileDialog::builder()
                    .title("Speichern unter")
                    .initial_name(self.suggested_name())
                    .build();

                let s = self.clone();
                dialog.save(Some(&self.window), gio::Cancellable::NONE, move |result| {
                    if let Ok(file) = result {
                        match file.path() {
                            Some(path) => s.write_to(path),
                            None => s.show_error(
                                "Nicht unterstützt",
                                "Nur lokale Dateien werden unterstützt.",
                            ),
                        }
                    }
                });
            }
        }
    }

    fn write_to(self: &Rc<Self>, path: PathBuf) {
        let data = self.current_text().into_bytes();
        let target = path.clone();
        let s = self.clone();
        off_thread(
            move || write_atomic(&target, &data),
            move |result| match result {
                Ok(()) => {
                    s.viewer.set_base_uri(base_uri(&path));
                    mark_recent(&path);
                    s.doc.borrow_mut().path = Some(path.clone());
                    s.buffer.set_modified(false);
                    s.update_title();
                    s.update_status();
                }
                Err(error) => s.show_error(
                    &format!("Speichern fehlgeschlagen: {}", path.display()),
                    &error.to_string(),
                ),
            },
        );
    }

    fn suggested_name(&self) -> String {
        self.doc
            .borrow()
            .path
            .as_ref()
            .and_then(|path| path.file_name())
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_else(|| "Unbenannt.md".to_string())
    }

    // ------------------------------------------------------------- Vorschau

    /// Koaleszierend statt debounced: eine Renderschleife pro Frame, aber
    /// maximale Latenz von 16 ms statt "erst wenn man aufhört zu tippen".
    fn schedule_preview(self: &Rc<Self>) {
        if self.preview_pending.replace(true) {
            return;
        }
        let s = self.clone();
        glib::timeout_add_local_once(Duration::from_millis(16), move || {
            s.preview_pending.set(false);
            // Erst rendern (baut ggf. das Backend), dann den Status aktualisieren –
            // sonst steht dort noch der Zustand vor dem Aufbau.
            s.refresh_preview();
            s.update_status();
        });
    }

    // ----------------------------------------------------- Suchen & Ersetzen

    fn show_search(self: &Rc<Self>, with_replace: bool) {
        // Im reinen Ansichtsmodus gibt es keinen Quelltext zum Durchsuchen.
        if !self.mode.get().shows_editor() {
            self.set_view_mode(ViewMode::Split, false);
        }
        self.search_bar.set_visible(true);
        self.replace_row.set_visible(with_replace);
        if !self.search_toggle.is_active() {
            self.search_toggle.set_active(true);
        }
        self.search_entry.grab_focus();

        if self.search_entry.text().is_empty() {
            // Markierung als Suchbegriff übernehmen, wenn sie einzeilig ist.
            let selection = self
                .buffer
                .selection_bounds()
                .map(|(start, end)| self.buffer.text(&start, &end, true).to_string());
            if let Some(selection) = selection.filter(|value| !value.contains('\n')) {
                self.search_entry.set_text(&selection);
            }
        }
        self.apply_search_text();
    }

    fn hide_search(&self) {
        self.search_bar.set_visible(false);
        if self.search_toggle.is_active() {
            self.search_toggle.set_active(false);
        }
        self.search_settings.set_search_text(Some(""));
        self.match_label.set_text("");
        self.view.grab_focus();
    }

    fn apply_search_text(&self) {
        let text = self.search_entry.text().to_string();
        self.search_settings.set_search_text(Some(text.as_str()));
        self.update_match_label();
        if !text.is_empty() {
            self.find_step(true);
        }
    }

    fn update_match_label(&self) {
        let text = self
            .search_settings
            .search_text()
            .map(|value| value.to_string())
            .unwrap_or_default();
        let label = if text.is_empty() {
            String::new()
        } else {
            match self.search_context.occurrences_count() {
                count if count < 0 => String::new(),
                0 => "keine Treffer".to_string(),
                1 => "1 Treffer".to_string(),
                count => format!("{count} Treffer"),
            }
        };
        self.match_label.set_text(&label);
    }

    fn find_step(&self, forward: bool) {
        let text = self
            .search_settings
            .search_text()
            .map(|value| value.to_string())
            .unwrap_or_default();
        if text.is_empty() {
            return;
        }
        let cursor = self.buffer.iter_at_mark(&self.buffer.get_insert());
        let found = if forward {
            self.search_context.forward(&cursor)
        } else {
            self.search_context.backward(&cursor)
        };
        if let Some((start, end, _wrapped)) = found {
            self.buffer.select_range(&start, &end);
            let mut start = start;
            self.view.scroll_to_iter(&mut start, 0.15, false, 0.0, 0.0);
        }
    }

    fn replace_current(&self) {
        let Some((start, end)) = self.buffer.selection_bounds() else {
            self.find_step(true);
            return;
        };
        let (mut start, mut end) = (start, end);
        let replacement = self.replace_entry.text().to_string();
        if self
            .search_context
            .replace(&mut start, &mut end, &replacement)
            .is_ok()
        {
            self.buffer.select_range(&start, &end);
            self.update_match_label();
            self.find_step(true);
        }
    }

    // ------------------------------------------------------ Zuletzt geöffnet

    fn refresh_open_popover(self: &Rc<Self>) {
        while let Some(child) = self.open_list.first_child() {
            self.open_list.remove(&child);
        }

        let open_item = gtk::Button::builder()
            .label("Datei öffnen…")
            .has_frame(false)
            .halign(gtk::Align::Start)
            .build();
        open_item.set_action_name(Some("win.open"));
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
        heading.add_css_class("recents-heading");
        heading.set_xalign(0.0);
        self.open_list.append(&heading);

        for (name, path) in recents {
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
                s.load_path(path.clone());
            });
            self.open_list.append(&button);
        }
    }

    /// Baut das Drei-Punkte-Menü: Design-Reihe mit Icons, darunter die Aktionen
    /// (Aufbau wie Apostrophes Popover: Widgets statt Menümodell).
    fn build_menu(self: &Rc<Self>) {
        let list = &self.menu_list;
        while let Some(child) = list.first_child() {
            list.remove(&child);
        }

        // Werkzeugzeile: Zoom-Stepper links, Design-Umschalter rechts
        let tools = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        tools.add_css_class("menu-tools");
        tools.set_margin_bottom(8);

        let stepper = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        stepper.add_css_class("linked");
        stepper.add_css_class("stepper");

        let zoom_out = gtk::Button::builder()
            .label("−")
            .tooltip_text("Kleiner (Ctrl+-)")
            .width_request(38)
            .build();
        zoom_out.set_action_name(Some("win.zoom-out"));

        let zoom_button = gtk::Button::builder()
            .label(format!("{} %", self.zoom.percent()))
            .tooltip_text("Zoom zurücksetzen (Ctrl+0)")
            .width_request(66)
            .build();
        zoom_button.set_action_name(Some("win.zoom-reset"));

        let zoom_in = gtk::Button::builder()
            .label("+")
            .tooltip_text("Größer (Ctrl++)")
            .width_request(38)
            .build();
        zoom_in.set_action_name(Some("win.zoom-in"));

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
            button.connect_toggled(move |button| {
                if button.is_active() && s.theme_mode.get() != mode {
                    s.set_theme_mode(mode);
                }
            });
            theme_row.append(&button);
            theme_buttons.push(button);
        }
        tools.append(&theme_row);
        *self.theme_buttons.borrow_mut() = theme_buttons;
        list.append(&tools);

        // Darstellung: Schalter rechts, Label links (ohne Überschrift)
        let gpu_row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        gpu_row.set_margin_start(4);
        gpu_row.set_margin_end(4);

        let gpu_label = gtk::Label::new(Some("GPU-Beschleunigung"));
        gpu_label.set_xalign(0.0);
        gpu_label.set_hexpand(true);
        gpu_label.set_tooltip_text(Some(
            "WebKit sofort wirksam, GTK-Renderer nach dem Neustart",
        ));
        let gpu_switch = gtk::Switch::builder()
            .active(self.settings.borrow().gpu)
            .valign(gtk::Align::Center)
            .tooltip_text("WebKit sofort wirksam, GTK-Renderer nach dem Neustart")
            .build();
        {
            let s = self.clone();
            gpu_switch.connect_active_notify(move |switch| s.set_gpu(switch.is_active()));
        }
        gpu_row.append(&gpu_label);
        gpu_row.append(&gpu_switch);
        list.append(&gpu_row);

        let groups: [&[(&str, &str, &str)]; 3] = [
            &[
                ("Neu", "Ctrl+N", "new"),
                ("Öffnen…", "Ctrl+O", "open"),
                ("Speichern", "Ctrl+S", "save"),
                ("Speichern unter…", "Ctrl+Shift+S", "save-as"),
            ],
            &[
                ("Suchen…", "Ctrl+F", "find"),
                ("Ersetzen…", "Ctrl+H", "find-replace"),
            ],
            &[
                ("Vollbild", "F11", "toggle-focus"),
                ("Beenden", "Ctrl+Q", "quit"),
            ],
        ];

        for group in groups {
            list.append(&menu_separator());
            for (label, accel, action) in group {
                list.append(&self.menu_entry(label, Some(accel), action));
            }
        }
    }

    fn menu_entry(self: &Rc<Self>, label: &str, accel: Option<&str>, action: &str) -> gtk::Button {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 24);
        let text = gtk::Label::new(Some(label));
        text.set_xalign(0.0);
        text.set_hexpand(true);
        row.append(&text);
        if let Some(accel) = accel {
            let hint = gtk::Label::new(Some(accel));
            hint.add_css_class("menu-accel");
            row.append(&hint);
        }

        let button = gtk::Button::builder().child(&row).has_frame(false).build();
        button.add_css_class("menu-row");

        let s = self.clone();
        let popover = self.menu_popover.clone();
        let action = action.to_string();
        button.connect_clicked(move |_| {
            popover.popdown();
            s.activate_action(&action);
        });
        button
    }

    fn activate_action(&self, name: &str) {
        if let Some(action) = self.window.lookup_action(name) {
            action.activate(None);
        }
    }

    fn refresh_preview(&self) {
        if !self.preview_scroller.is_visible() {
            return;
        }
        if self.buffer.char_count() as usize > PREVIEW_LIMIT_CHARS {
            self.viewer
                .set_notice("Vorschau für sehr große Dokumente deaktiviert (über 3 Mio. Zeichen).");
            return;
        }
        self.viewer.fit_width();
        self.viewer.set_markdown(&self.current_text());
    }

    // ---------------------------------------------------------------- Status

    fn after_zoom(self: &Rc<Self>) {
        self.viewer.set_zoom(self.zoom.percent());
        self.update_status();
        self.settings.borrow_mut().zoom = self.zoom.level();
        self.settings.borrow_mut().save();
    }

    fn update_title(&self) {
        let modified = self.buffer.is_modified();
        let name = self.suggested_name();
        let marker = if modified { " •" } else { "" };
        self.window.set_title(Some(&format!("{name}{marker}")));
        self.title.set_text(&format!("{name}{marker}"));
    }

    fn update_status(&self) {
        let path = self.doc.borrow().path.clone();
        self.status_path.set_text(
            &path
                .map(|path| path.display().to_string())
                .unwrap_or_else(|| "Neues Dokument".to_string()),
        );

        let lines = self.buffer.line_count();
        let chars = self.buffer.char_count();
        let zoom = self.zoom.percent();
        let backend = if self.viewer.used_fallback() {
            "WebKit (großes Dokument)".to_string()
        } else {
            self.viewer.backend_name().to_string()
        };
        self.status_stats.set_text(&format!(
            "{lines} Zeilen · {chars} Zeichen · {zoom} % · {backend}"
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
        settings.width = self.window.width().max(480);
        settings.height = self.window.height().max(360);
        // Trennposition nur übernehmen, wenn sie gerade sichtbar ist.
        if self.mode.get() == ViewMode::Split {
            settings.paned = self.paned.position().max(160);
        } else {
            settings.paned = self.saved_paned.get().max(160);
        }
        settings.save();
    }
}

// ------------------------------------------------------------- Hilfsfunktionen

/// Zuletzt geöffnete Markdown-Dateien aus dem systemweiten Recent-Manager.
fn recent_files(limit: usize) -> Vec<(String, PathBuf)> {
    let manager = gtk::RecentManager::default();
    manager
        .items()
        .into_iter()
        .filter(|info| info.exists())
        .filter(|info| {
            let uri = info.uri().to_lowercase();
            [".md", ".markdown", ".mdown", ".txt"]
                .iter()
                .any(|extension| uri.ends_with(extension))
        })
        .filter_map(|info| {
            let file = gio::File::for_uri(&info.uri());
            let path = file.path()?;
            Some((info.display_name().to_string(), path))
        })
        .take(limit)
        .collect()
}

/// Basis-URI für relative Bilder: das Verzeichnis der Datei.
fn base_uri(path: &Path) -> Option<String> {
    let directory = path.parent()?;
    let uri = gio::File::for_path(directory).uri().to_string();
    Some(if uri.ends_with('/') {
        uri
    } else {
        format!("{uri}/")
    })
}

fn mark_recent(path: &Path) {
    let file = gio::File::for_path(path);
    let uri = file.uri();
    gtk::RecentManager::default().add_item(uri.as_str());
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
    let current = settings.gtk_theme_name().map(|value| value.to_string());
    if current.as_deref() != name {
        settings.set_gtk_theme_name(name);
    }
}

/// Rückfall-Theme, wenn das System-Theme die gewünschte Variante nicht mitbringt
/// (z. B. ein Theme, das nur dunkel existiert). Mint-Y bzw. Adwaita sind immer da.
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

fn confirm(
    parent: &gtk::ApplicationWindow,
    message: &str,
    detail: &str,
    accept: &str,
    on_accept: impl FnOnce() + 'static,
) {
    let dialog = gtk::AlertDialog::builder()
        .message(message)
        .detail(detail)
        .modal(true)
        .build();
    dialog.set_buttons(&["Abbrechen", accept]);
    dialog.set_cancel_button(0);
    dialog.set_default_button(1);

    dialog.choose(Some(parent), gio::Cancellable::NONE, move |result| {
        if let Ok(choice) = result
            && choice == 1
        {
            on_accept();
        }
    });
}

/// Führt blockierende Datei-I/O in einem Thread aus und liefert das Ergebnis
/// im Main-Loop zurück. Kein `gio`-Async-Boilerplate, kein UI-Stall.
fn off_thread<T, W, D>(work: W, done: D)
where
    T: Send + 'static,
    W: FnOnce() -> T + Send + 'static,
    D: FnOnce(T) + 'static,
{
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = sender.send(work());
    });

    let mut done = Some(done);
    glib::timeout_add_local(Duration::from_millis(8), move || {
        match receiver.try_recv() {
            Ok(value) => {
                if let Some(callback) = done.take() {
                    callback(value);
                }
                glib::ControlFlow::Break
            }
            Err(TryRecvError::Empty) => glib::ControlFlow::Continue,
            Err(TryRecvError::Disconnected) => glib::ControlFlow::Break,
        }
    });
}

/// Atomar speichern: temporäre Datei im Zielverzeichnis + `rename`.
fn write_atomic(path: &Path, data: &[u8]) -> std::io::Result<()> {
    use std::io::Write;

    let directory = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_else(|| "dokument.md".to_string());
    let temporary = directory.join(format!(".{}.tmp.{}", name, std::process::id()));

    {
        let mut file = std::fs::File::create(&temporary)?;
        file.write_all(data)?;
        file.sync_all()?;
    }
    if let Ok(metadata) = std::fs::metadata(path) {
        let _ = std::fs::set_permissions(&temporary, metadata.permissions());
    }
    std::fs::rename(&temporary, path)?;
    if let Ok(handle) = std::fs::File::open(&directory) {
        let _ = handle.sync_all();
    }
    Ok(())
}
