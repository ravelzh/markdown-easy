//! Einstiegspunkt: CLI-Optionen, GApplication-Lifecycle, globale Tastenkürzel.

mod io;
mod markdown;
mod preview;
mod settings;
mod theme;
mod window;
mod zoom;

use gtk::prelude::*;
use gtk::{gio, glib};

pub const APP_ID: &str = "org.ravel.MarkdownEasy";
pub const APP_NAME: &str = "Markdown Easy";

fn main() -> glib::ExitCode {
    for arg in std::env::args().skip(1) {
        match arg.as_str() {
            "--version" | "-V" => {
                println!("markdown-easy {}", env!("CARGO_PKG_VERSION"));
                return glib::ExitCode::SUCCESS;
            }
            "--help" | "-h" => {
                print_help();
                return glib::ExitCode::SUCCESS;
            }
            _ => {}
        }
    }

    // GPU-Wahl muss vor gtk::init() stehen: GSK liest die Variable beim Start.
    if !settings::Settings::load().gpu && std::env::var_os("GSK_RENDERER").is_none() {
        // SAFETY: läuft einthreadig vor dem Start von GTK/GLib.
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

fn print_help() {
    println!(
        "{name} {ver} — schneller, intuitiver Markdown-Reader & Editor\n\n\
         Aufruf:\n  markdown-easy [DATEI...]\n\n\
         Wichtige Kürzel:\n  \
           Ctrl+1 / 2 / 3   Quelltext / Geteilt / Lesemodus (F9 schaltet durch)\n  \
           F8, Ctrl+Shift+W Volle Seitenbreite umschalten (ideal für große Tabellen)\n  \
           F7, Ctrl+Shift+O Gliederung (Inhaltsverzeichnis)\n  \
           F11              Vollbild umschalten\n  \
           Ctrl+F / Ctrl+H  Suchen / Ersetzen\n  \
           Ctrl+P           Drucken / als PDF exportieren",
        name = APP_NAME,
        ver = env!("CARGO_PKG_VERSION"),
    );
}

fn register_accels(app: &gtk::Application) {
    let accels: &[(&str, &[&str])] = &[
        ("win.new", &["<Ctrl>N"]),
        ("win.open", &["<Ctrl>O"]),
        ("win.save", &["<Ctrl>S"]),
        ("win.save-as", &["<Ctrl><Shift>S"]),
        ("win.print", &["<Ctrl>P"]),
        (
            "win.zoom-in",
            &[
                "<Ctrl>plus",
                "<Ctrl>equal",
                "<Ctrl>KP_Add",
                "<Ctrl><Shift>plus",
                "<Ctrl>asterisk",
            ],
        ),
        ("win.zoom-out", &["<Ctrl>minus", "<Ctrl>KP_Subtract"]),
        ("win.zoom-reset", &["<Ctrl>0", "<Ctrl>KP_0"]),
        ("win.menu", &["F10"]),
        ("win.find", &["<Ctrl>F"]),
        ("win.find-replace", &["<Ctrl>H"]),
        ("win.search-next", &["<Ctrl>G", "F3"]),
        ("win.search-prev", &["<Ctrl><Shift>G", "<Shift>F3"]),
        ("win.toc", &["F7", "<Ctrl><Shift>O"]),
        ("win.toggle-width", &["F8", "<Ctrl><Shift>W"]),
        ("win.view-mode", &["F9"]),
        ("win.view-editor", &["<Ctrl>1"]),
        ("win.view-split", &["<Ctrl>2"]),
        ("win.view-viewer", &["<Ctrl>3"]),
        ("win.theme-cycle", &["<Ctrl>T"]),
        ("win.toggle-fullscreen", &["F11"]),
        ("win.quit", &["<Ctrl>Q", "<Ctrl>W"]),
    ];

    for (action, keys) in accels {
        app.set_accels_for_action(action, keys);
    }
}
