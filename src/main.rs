//! Entry point: CLI parsing, GApplication lifecycle, global shortcuts.

#![deny(unsafe_code)]

#[allow(unsafe_code)]
mod gpu;
mod history;
mod io;
mod link;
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
    let (cli_gpu, args) = match parse_cli(std::env::args()) {
        Cli::Run { gpu, args } => (gpu, args),
        Cli::Exit => return glib::ExitCode::SUCCESS,
    };
    // Must run before gtk::init() so GSK picks up the renderer override.
    gpu::configure(settings::Settings::load().gpu, cli_gpu);

    let app = gtk::Application::builder()
        .application_id(APP_ID)
        .flags(gio::ApplicationFlags::HANDLES_OPEN)
        .build();
    app.connect_startup(|app| {
        theme::install();
        register_accels(app);
    });
    app.connect_activate(|app| window::present(app, None));
    app.connect_open(|app, files, _hint| {
        if files.is_empty() {
            window::present(app, None);
        }
        for file in files {
            window::present(app, file.path());
        }
    });
    app.run_with_args(&args)
}

enum Cli {
    Run {
        gpu: gpu::CliOverride,
        args: Vec<String>,
    },
    /// `--help`/`--version` were handled; exit without starting GTK.
    Exit,
}

/// Consumes our own flags; everything else is passed on to GApplication.
fn parse_cli(mut raw: impl Iterator<Item = String>) -> Cli {
    let mut gpu = gpu::CliOverride::Auto;
    let mut args: Vec<String> = raw.next().into_iter().collect();
    for arg in raw {
        match arg.as_str() {
            "--version" | "-V" => {
                println!("markdown-easy {}", env!("CARGO_PKG_VERSION"));
                return Cli::Exit;
            }
            "--help" | "-h" => {
                print_help();
                return Cli::Exit;
            }
            "--no-gpu" | "--software" => gpu = gpu::CliOverride::ForceSoftware,
            "--gpu" => gpu = gpu::CliOverride::ForceGpu,
            _ => args.push(arg),
        }
    }
    Cli::Run { gpu, args }
}

fn print_help() {
    println!(
        "{name} {ver} — schneller, intuitiver Markdown-Reader & Editor\n\n\
         Aufruf:\n  markdown-easy [OPTIONEN] [DATEI...]\n\n\
         Optionen:\n  \
           --no-gpu         Software-Rendering erzwingen (z. B. unter Xephyr/VNC/RDP)\n  \
           --gpu            GPU-Beschleunigung erzwingen\n  \
           -V, --version    Programmversion anzeigen\n  \
           -h, --help       Diese Hilfe anzeigen\n\n\
         Wichtige Kürzel:\n  \
           Ctrl+1 / 2 / 3   Quelltext / Geteilt / Lesemodus (F9 schaltet durch)\n  \
           F8, Ctrl+Shift+W Volle Seitenbreite umschalten (ideal für große Tabellen)\n  \
           F7, Ctrl+Shift+O Gliederung (Inhaltsverzeichnis)\n  \
           F11              Vollbild umschalten\n  \
           Ctrl+F / Ctrl+H  Suchen / Ersetzen\n  \
           Alt+← / Alt+→    Zurück / Vor in verlinkten Dokumenten (Alt+Pos1: Einstieg)\n  \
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

#[cfg(test)]
mod tests {
    use super::*;

    fn run(args: &[&str]) -> (gpu::CliOverride, Vec<String>) {
        match parse_cli(args.iter().map(|s| s.to_string())) {
            Cli::Run { gpu, args } => (gpu, args),
            Cli::Exit => panic!("unexpected exit"),
        }
    }

    #[test]
    fn own_flags_are_consumed_rest_is_passed_on() {
        let (gpu, args) = run(&["me", "--no-gpu", "a.md", "--gapplication-service"]);
        assert_eq!(gpu, gpu::CliOverride::ForceSoftware);
        assert_eq!(args, ["me", "a.md", "--gapplication-service"]);
        assert_eq!(run(&["me", "--gpu"]).0, gpu::CliOverride::ForceGpu);
        assert_eq!(run(&["me"]).0, gpu::CliOverride::Auto);
    }

    #[test]
    fn version_exits_without_gtk() {
        let raw = ["me", "-V", "a.md"].iter().map(|s| s.to_string());
        assert!(matches!(parse_cli(raw), Cli::Exit));
    }
}
