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

use crate::preview::{PREVIEW_LIMIT_CHARS, Preview};
use crate::settings::Settings;
use crate::theme;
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
    preview: Preview,
    preview_button: gtk::ToggleButton,
    paned: gtk::Paned,
    zoom: Zoom,
    settings: RefCell<Settings>,
    doc: RefCell<Doc>,
    preview_pending: Cell<bool>,
    closing: Cell<bool>,
}

pub fn present(app: &gtk::Application, path: Option<PathBuf>) {
    let editor = Editor::build(app);
    match path {
        Some(path) => editor.load_path(path),
        None => editor.schedule_preview(),
    }
    editor.window.present();
    editor.view.grab_focus();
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
        let preview = Preview::new();
        let preview_scroller = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vexpand(true)
            .hexpand(true)
            .child(preview.widget())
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

        // --- Kopfleiste ------------------------------------------------------
        let header = gtk::HeaderBar::new();

        let open_button = gtk::Button::builder()
            .icon_name("document-open-symbolic")
            .tooltip_text("Öffnen (Ctrl+O)")
            .build();
        open_button.set_action_name(Some("win.open"));

        let save_button = gtk::Button::builder()
            .icon_name("document-save-symbolic")
            .tooltip_text("Speichern (Ctrl+S)")
            .build();
        save_button.set_action_name(Some("win.save"));

        header.pack_start(&open_button);
        header.pack_start(&save_button);

        let title = gtk::Label::new(Some("Unbenannt.md"));
        title.add_css_class("doc-title");
        header.set_title_widget(Some(&title));

        let preview_button = gtk::ToggleButton::builder()
            .icon_name("view-dual-symbolic")
            .tooltip_text("Vorschau (F9)")
            .active(settings.preview)
            .build();
        header.pack_end(&preview_button);

        let menu = gio::Menu::new();
        menu.append(Some("Neu"), Some("win.new"));
        menu.append(Some("Öffnen…"), Some("win.open"));
        menu.append(Some("Speichern"), Some("win.save"));
        menu.append(Some("Speichern unter…"), Some("win.save-as"));
        menu.append(Some("Zoom zurücksetzen"), Some("win.zoom-reset"));
        menu.append(Some("Vorschau"), Some("win.toggle-preview"));
        menu.append(Some("Vollbild"), Some("win.toggle-focus"));
        menu.append(Some("Beenden"), Some("win.quit"));

        let menu_button = gtk::MenuButton::builder()
            .icon_name("open-menu-symbolic")
            .tooltip_text("Menü")
            .menu_model(&menu)
            .build();
        header.pack_end(&menu_button);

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
        zoom.attach(preview.widget(), "zoom-preview", 16.0);

        let editor = Rc::new(Editor {
            window,
            title,
            status_path,
            status_stats,
            buffer,
            view,
            editor_scroller,
            preview_scroller,
            preview,
            preview_button,
            paned,
            zoom,
            settings: RefCell::new(settings),
            doc: RefCell::new(Doc { path: None }),
            preview_pending: Cell::new(false),
            closing: Cell::new(false),
        });

        editor.wire_actions();
        editor.wire_events();
        editor.apply_theme();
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

        // Zustandsbehaftet, damit das Menü einen Haken zeigt und die Einstellung
        // sichtbar bleibt – Vorschau ist standardmäßig an.
        let preview_state = self.settings.borrow().preview;
        let action =
            gio::SimpleAction::new_stateful("toggle-preview", None, &preview_state.to_variant());
        {
            let s = self.clone();
            action.connect_activate(move |action, _| {
                let next = !action
                    .state()
                    .and_then(|state| state.get::<bool>())
                    .unwrap_or(false);
                action.set_state(&next.to_variant());
                s.preview_button.set_active(next);
            });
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
            s.update_status();
            s.schedule_preview();
        });

        let s = self.clone();
        self.buffer
            .connect_modified_changed(move |_| s.update_title());

        let s = self.clone();
        self.preview_button.connect_toggled(move |button| {
            let active = button.is_active();
            s.settings.borrow_mut().preview = active;
            s.preview_scroller.set_visible(active);
            if let Some(action) = s
                .window
                .lookup_action("toggle-preview")
                .and_then(|action| action.downcast::<gio::SimpleAction>().ok())
            {
                action.set_state(&active.to_variant());
            }
            if active {
                s.schedule_preview();
            }
        });

        self.wire_scroll_sync();
        self.wire_zoom_wheel(&self.view);
        self.wire_zoom_wheel(self.preview.widget());
        self.wire_close();

        // Theme-Wechsel zur Laufzeit übernehmen (hell <-> dunkel, Theme-Editor).
        let s = self.clone();
        theme::watch(move || s.apply_theme());

        // Nach dem ersten Map ist der Style aufgelöst: Farben korrigieren.
        let s = self.clone();
        self.window.connect_map(move |_| s.apply_theme());
    }

    /// Style-Scheme und Vorschaufarben an das aktuelle System-Theme anpassen.
    fn apply_theme(&self) {
        let dark = theme::dark_for(&self.view);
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
        self.preview
            .set_palette(background.as_deref(), foreground.as_deref(), dark);

        if std::env::var_os("MARKDOWN_EASY_DEBUG").is_some() {
            eprintln!("[theme] dark={dark} scheme={scheme_id} bg={background:?} fg={foreground:?}");
        }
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
        self.schedule_preview();
        self.view.grab_focus();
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
            s.refresh_preview();
        });
    }

    fn refresh_preview(&self) {
        if !self.preview_scroller.is_visible() {
            return;
        }
        if self.buffer.char_count() as usize > PREVIEW_LIMIT_CHARS {
            self.preview.set_notice(
                "Vorschau für sehr große Dokumente deaktiviert (über 1,5 Mio. Zeichen).",
            );
            return;
        }
        self.preview.set_markdown(&self.current_text());
    }

    // ---------------------------------------------------------------- Status

    fn after_zoom(self: &Rc<Self>) {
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
        self.status_stats
            .set_text(&format!("{lines} Zeilen · {chars} Zeichen · {zoom} %"));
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
        settings.preview = self.preview_scroller.is_visible();
        settings.width = self.window.width().max(480);
        settings.height = self.window.height().max(360);
        settings.paned = self.paned.position().max(160);
        settings.save();
    }
}

// ------------------------------------------------------------- Hilfsfunktionen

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
