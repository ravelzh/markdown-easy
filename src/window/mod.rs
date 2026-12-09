//! Main window: state and assembly. Behaviour lives in the submodules.

mod actions;
mod appearance;
mod document;
mod events;
mod header;
mod layout;
mod menu;
mod navigation;
mod search;
mod toc;
mod trail;
mod view;

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;

use gtk::prelude::*;

use crate::history::History;
use crate::io::FileWatcher;
use crate::preview::Preview;
use crate::settings::{Settings, ThemeMode, ViewMode};
use crate::zoom::Zoom;
use header::Header;
use layout::{SearchUi, StatusBar};
use trail::TrailBar;

pub struct AppWindow {
    window: gtk::ApplicationWindow,
    header: Header,
    status: StatusBar,
    search: SearchUi,
    trail: TrailBar,
    buffer: sourceview5::Buffer,
    view: sourceview5::View,
    editor_scroller: gtk::ScrolledWindow,
    preview_scroller: gtk::ScrolledWindow,
    preview: Preview,
    paned: gtk::Paned,
    /// Menu widgets that are rebuilt with the menu; synced from settings.
    width_switch: RefCell<gtk::Switch>,
    theme_buttons: RefCell<Vec<gtk::ToggleButton>>,
    zoom_button: RefCell<gtk::Button>,
    zoom: Zoom,
    settings: RefCell<Settings>,
    path: RefCell<Option<PathBuf>>,
    history: RefCell<History>,
    watcher: FileWatcher,
    status_flash: RefCell<Option<String>>,
    mode: Cell<ViewMode>,
    theme_mode: Cell<ThemeMode>,
    original_theme_name: RefCell<Option<String>>,
    original_prefer_dark: Cell<bool>,
    saved_paned: Cell<i32>,
    preview_pending: Cell<bool>,
    /// Set while widgets are updated programmatically, so their handlers ignore it.
    syncing_widgets: Cell<bool>,
    closing: Cell<bool>,
    /// Bumped per `load()`; a finished read with an older ticket is dropped.
    load_seq: Cell<u64>,
    /// Bumped on every buffer change; detects edits made while a read was running.
    edit_seq: Cell<u64>,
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
        let editor = layout::editor();
        let (preview, preview_scroller) = layout::preview(&settings);
        let paned = layout::paned(&editor.scroller, &preview_scroller, settings.paned);
        let search = layout::search(&editor.buffer);
        let header = header::header(&settings);
        let status = layout::status();
        let trail = TrailBar::new();
        let rows = [
            trail.root.upcast_ref(),
            search.bar.upcast_ref(),
            paned.upcast_ref(),
            status.bar.upcast_ref(),
        ];
        let window = layout::window(app, &settings, &header.bar, &rows);
        let zoom = Zoom::new(settings.zoom);
        zoom.attach(&editor.view, "zoom-editor", 14.5);
        let (theme_name, prefer_dark) = appearance::system_theme();

        let win = Rc::new(AppWindow {
            window,
            header,
            status,
            search,
            trail,
            buffer: editor.buffer,
            view: editor.view,
            editor_scroller: editor.scroller,
            preview_scroller,
            preview,
            paned,
            width_switch: RefCell::default(),
            theme_buttons: RefCell::default(),
            zoom_button: RefCell::default(),
            zoom,
            path: RefCell::default(),
            history: RefCell::default(),
            watcher: FileWatcher::new(),
            status_flash: RefCell::default(),
            mode: Cell::new(settings.view),
            theme_mode: Cell::new(settings.theme),
            original_theme_name: RefCell::new(theme_name),
            original_prefer_dark: Cell::new(prefer_dark),
            saved_paned: Cell::new(settings.paned),
            settings: RefCell::new(settings),
            preview_pending: Cell::default(),
            syncing_widgets: Cell::default(),
            closing: Cell::default(),
            load_seq: Cell::default(),
            edit_seq: Cell::default(),
        });
        win.init();
        win
    }

    fn init(self: &Rc<Self>) {
        self.wire_actions();
        self.wire_events();
        self.wire_navigation();
        self.build_menu();
        self.apply_gtk_theme(self.theme_mode.get());
        self.preview.set_zoom(self.zoom.percent());
        self.refresh_scheme();
        self.set_view_mode(self.mode.get(), false);
        self.update_chrome();
        self.update_status();
    }
}
