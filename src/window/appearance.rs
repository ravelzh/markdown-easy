//! Appearance: light/dark theme handling and GPU toggle.

use std::path::PathBuf;
use std::rc::Rc;

use gtk::glib;
use gtk::prelude::*;
use sourceview5::prelude::*;

use super::AppWindow;
use crate::settings::ThemeMode;
use crate::theme;

impl AppWindow {
    // ------------------------------------------------------------- Theme & GPU

    pub(super) fn set_gpu(&self, enabled: bool) {
        {
            let mut settings = self.settings.borrow_mut();
            settings.gpu = enabled;
            settings.save();
        }
        self.preview.set_gpu(enabled && crate::gpu::is_active());
    }

    pub(super) fn set_theme_mode(self: &Rc<Self>, mode: ThemeMode) {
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

    pub(super) fn apply_gtk_theme(&self, mode: ThemeMode) {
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

    pub(super) fn verify_gtk_theme(self: &Rc<Self>) {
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

    pub(super) fn refresh_scheme(&self) {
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

    pub(super) fn log_backends(&self) {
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

/// GTK theme name and dark preference before the app changes anything (for "System").
pub(super) fn system_theme() -> (Option<String>, bool) {
    let settings = gtk::Settings::default();
    let name = settings
        .as_ref()
        .and_then(|s| s.gtk_theme_name())
        .map(|n| n.to_string());
    let dark = settings.is_some_and(|s| s.is_gtk_application_prefer_dark_theme());
    (name, dark)
}
