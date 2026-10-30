//! Theme-Integration: eigenes CSS, Farberkennung aus dem System, Live-Wechsel.

use std::rc::Rc;

use gtk::prelude::*;
use gtk::{gdk, gio};

/// Bewusst klein: alles, was das System-Theme schon richtig macht, wird nicht überschrieben.
pub const APP_CSS: &str = r#"
.statusbar {
  padding: 3px 12px;
  border-top: 1px solid alpha(currentColor, 0.10);
}
.statusbar label {
  font-size: 90%;
  opacity: 0.7;
}
.doc-title {
  font-weight: 600;
}
.search-bar {
  padding: 6px 10px;
  border-bottom: 1px solid alpha(currentColor, 0.10);
}
.match-count {
  font-size: 90%;
  opacity: 0.7;
}
.recents-heading {
  font-size: 85%;
  opacity: 0.6;
  padding: 4px 8px 2px 8px;
}
.menu-row {
  padding: 4px 6px;
}
.theme-switcher {
  margin-bottom: 6px;
}
.menu-accel {
  margin-left: 24px;
  opacity: 0.65;
}
.menu-caption {
  font-size: 85%;
  opacity: 0.55;
  margin: 10px 0 5px 6px;
}
.menu-sep {
  background-color: alpha(currentColor, 0.18);
  min-height: 1px;
  margin: 4px 2px;
}
.preview-pane text {
  background-color: alpha(currentColor, 0.0);
}
"#;

pub fn install() {
    let provider = gtk::CssProvider::new();
    provider.load_from_string(APP_CSS);
    if let Some(display) = gdk::Display::default() {
        gtk::style_context_add_provider_for_display(
            &display,
            &provider,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
    }
}

/// Ist das System-Theme dunkel? Primär über die tatsächlich aufgelöste
/// Vordergrundfarbe des Widgets — das funktioniert auch bei eigenen Themes
/// (z. B. RavelOS-HUD-Phosphor), bei denen Name und Portal-Einstellung
/// nicht zusammenpassen.
pub fn dark_for(widget: &impl IsA<gtk::Widget>) -> bool {
    let color = foreground(widget);
    let luminance = 0.2126 * color.red() + 0.7152 * color.green() + 0.0722 * color.blue();
    // Fast schwarz/weiß heißt "Style noch nicht aufgelöst" -> raten.
    if (0.02..0.98).contains(&luminance) {
        return luminance > 0.5;
    }
    dark()
}

/// Fallback ohne Widget: Theme-Name, Prefer-Dark-Flag, dann Portal-Einstellung.
pub fn dark() -> bool {
    if let Some(settings) = gtk::Settings::default() {
        if settings.is_gtk_application_prefer_dark_theme() {
            return true;
        }
        if settings
            .gtk_theme_name()
            .map(|name| name.to_lowercase().contains("dark"))
            .unwrap_or(false)
        {
            return true;
        }
    }
    color_scheme_dark().unwrap_or(false)
}

/// Liest `color-scheme` aus den bekannten Schemata, ohne bei fehlendem
/// Schema abzustürzen (Mint hat nicht alle GNOME-Schemata).
fn color_scheme_dark() -> Option<bool> {
    let source = gio::SettingsSchemaSource::default()?;
    for id in ["org.gnome.desktop.interface", "org.x.apps.portal"] {
        let Some(schema) = source.lookup(id, true) else {
            continue;
        };
        let settings = gio::Settings::new_full(&schema, gio::SettingsBackend::NONE, None);
        let has_key = settings
            .settings_schema()
            .map(|schema| schema.has_key("color-scheme"))
            .unwrap_or(false);
        if has_key {
            return Some(settings.string("color-scheme") == "prefer-dark");
        }
    }
    None
}

/// Meldet Theme- und Farbschema-Wechsel, damit die App ohne Neustart folgt.
pub fn watch(callback: impl Fn() + 'static) {
    let callback = Rc::new(callback);

    if let Some(settings) = gtk::Settings::default() {
        let callback = callback.clone();
        settings.connect_gtk_theme_name_notify(move |_| callback());
    }

    if let Some(source) = gio::SettingsSchemaSource::default() {
        for id in ["org.gnome.desktop.interface", "org.x.apps.portal"] {
            let Some(schema) = source.lookup(id, true) else {
                continue;
            };
            let settings = gio::Settings::new_full(&schema, gio::SettingsBackend::NONE, None);
            let callback = callback.clone();
            settings.connect_changed(Some("color-scheme"), move |_, _| callback());
        }
    }
}

/// Vordergrundfarbe des aktuellen Themes (Basis für abgeleitete Farben).
#[allow(deprecated)]
pub fn foreground(widget: &impl IsA<gtk::Widget>) -> gdk::RGBA {
    widget.as_ref().style_context().color()
}

/// RGBA -> CSS-Hex, optional mit Alpha (für abgeblendete Text-Tags).
pub fn hex(color: &gdk::RGBA, alpha: Option<u8>) -> String {
    let channel = |value: f32| (value.clamp(0.0, 1.0) * 255.0).round() as u8;
    let (r, g, b) = (
        channel(color.red()),
        channel(color.green()),
        channel(color.blue()),
    );
    match alpha {
        Some(a) => format!("#{r:02x}{g:02x}{b:02x}{a:02x}"),
        None => format!("#{r:02x}{g:02x}{b:02x}"),
    }
}
