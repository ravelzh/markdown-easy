//! Main window: layout, actions, view modes, theme, status. Features live in submodules.

mod document;
mod menu;
mod navigation;
mod search;

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use gtk::glib::variant::ToVariant;
use gtk::prelude::*;
use gtk::{gdk, gio, glib, pango};
use sourceview5::prelude::*;

use crate::history::History;
use crate::io::FileWatcher;
use crate::markdown::{DocStats, PREVIEW_LIMIT_CHARS};
use crate::preview::Preview;
use crate::settings::{Settings, ThemeMode, ViewMode};
use crate::theme;
use crate::zoom::Zoom;
use navigation::TrailBar;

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
    history: RefCell<History>,
    trail: TrailBar,
}

pub fn present(app: &gtk::Application, path: Option<PathBuf>) {
    let win = AppWindow::build(app);
    match path {
        Some(path) => win.load_path(path),
        None => {
            // Start empty documents in editor mode.
            win.set_view_mode(ViewMode::Editor, false);
            win.schedule_preview();
        }
    }
    win.window.present();
}

impl AppWindow {
    fn build(app: &gtk::Application) -> Rc<Self> {
        let settings = Settings::load();

        // --- Source editor ---------------------------------------------------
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

        // --- Preview (lazy WebView) ------------------------------------------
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

        // --- Search and replace bar ------------------------------------------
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

        // --- Header bar ------------------------------------------------------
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

        // --- Status bar ------------------------------------------------------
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

        let trail = TrailBar::new();
        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root.append(&trail.root);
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
            history: RefCell::new(History::default()),
            trail,
        });

        win.wire_actions();
        win.wire_events();
        win.wire_navigation();
        win.build_menu();
        win.apply_gtk_theme(initial_theme);
        win.preview.set_zoom(win.zoom.percent());
        win.refresh_scheme();
        win.set_view_mode(initial_view, false);
        win.update_chrome();
        win.update_status();
        win
    }

    // ------------------------------------------------------------- Actions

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

    // ------------------------------------------------------------- Events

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

        let s = self.clone();
        self.window.connect_fullscreened_notify(move |_| {
            s.update_chrome();
        });

        // Escape closes search first; in fullscreen viewer mode it exits fullscreen.
        // Capture phase so link navigation keys win over editor/WebView bindings.
        let key_ctl = gtk::EventControllerKey::new();
        key_ctl.set_propagation_phase(gtk::PropagationPhase::Capture);
        {
            let s = self.clone();
            key_ctl.connect_key_pressed(move |_, key, _, state| {
                if s.handle_nav_key(key, state) {
                    return glib::Propagation::Stop;
                }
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

        // Search & replace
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

        let s = self.clone();
        self.open_popover
            .connect_show(move |_| s.refresh_open_popover());

        let s = self.clone();
        self.toc_popover
            .connect_show(move |_| s.refresh_toc_popover());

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

    // --------------------------------------------------- View & full width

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

        // Preserve reading position when switching between preview and editor.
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

        // Retarget open search bar to the new mode.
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

        // Hide Save in pure viewer mode unless the buffer has unsaved edits.
        self.save_box.set_visible(mode.shows_editor() || modified);
        self.width_toggle.set_visible(mode.shows_preview());
        self.unfullscreen_button.set_visible(fullscreen);
        self.statusbar.set_visible(!fullscreen);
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

    // --------------------------------------------------- Scroll, zoom & drop

    /// Line-accurate scroll sync using the top visible editor line.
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

    // ------------------------------------------------------------- Preview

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

    // ------------------------------------------------------------- Status & persistence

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
