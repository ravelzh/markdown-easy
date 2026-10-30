//! Einstiegspunkt: GApplication-Lifecycle, CSS, globale Tastenkürzel.

mod htmlpreview;
mod preview;
mod settings;
mod theme;
mod viewer;
mod window;
mod zoom;

use gtk::prelude::*;
use gtk::{gio, glib};

pub const APP_ID: &str = "org.ravel.MarkdownEasy";
pub const APP_NAME: &str = "Markdown Easy";

fn main() -> glib::ExitCode {
    if std::env::args().any(|arg| arg == "--version" || arg == "-V") {
        println!("markdown-easy {}", env!("CARGO_PKG_VERSION"));
        return glib::ExitCode::SUCCESS;
    }

    // GPU-Wahl muss vor gtk::init() stehen: GSK liest die Variable beim Start.
    if !settings::Settings::load().gpu && std::env::var_os("GSK_RENDERER").is_none() {
        // SAFETY: läuft vor dem Start jeglicher Threads.
        unsafe { std::env::set_var("GSK_RENDERER", "cairo") };
    }

    let app = gtk::Application::builder()
        .application_id(APP_ID)
        .flags(gio::ApplicationFlags::HANDLES_OPEN)
        .build();

    app.connect_startup(|app| {
        theme::install();
        register_accels(app);
    });

    app.connect_activate(|app| {
        window::present(app, None);
    });

    app.connect_open(|app, files, _hint| {
        if files.is_empty() {
            window::present(app, None);
            return;
        }
        for file in files {
            window::present(app, file.path());
        }
    });

    app.run()
}

fn register_accels(app: &gtk::Application) {
    let accels: &[(&str, &[&str])] = &[
        ("win.new", &["<Ctrl>N"]),
        ("win.open", &["<Ctrl>O"]),
        ("win.save", &["<Ctrl>S"]),
        ("win.save-as", &["<Ctrl><Shift>S"]),
        (
            "win.zoom-in",
            &["<Ctrl>plus", "<Ctrl>equal", "<Ctrl>KP_Add"],
        ),
        ("win.zoom-out", &["<Ctrl>minus", "<Ctrl>KP_Subtract"]),
        ("win.zoom-reset", &["<Ctrl>0", "<Ctrl>KP_0"]),
        ("win.menu", &["F10"]),
        ("win.find", &["<Ctrl>F"]),
        ("win.find-replace", &["<Ctrl>H"]),
        ("win.search-next", &["<Ctrl>G"]),
        ("win.search-prev", &["<Ctrl><Shift>G"]),
        ("win.view-mode", &["F9"]),
        ("win.view-editor", &["<Ctrl>1"]),
        ("win.view-split", &["<Ctrl>2"]),
        ("win.view-viewer", &["<Ctrl>3"]),
        ("win.theme-cycle", &["<Ctrl>T"]),
        ("win.toggle-focus", &["F11"]),
        ("win.quit", &["<Ctrl>Q"]),
    ];

    for (action, keys) in accels {
        app.set_accels_for_action(action, keys);
    }
}
