//! System theme detection, minimal app CSS, and live theme-change watching.

use std::rc::Rc;

use gtk::prelude::*;
use gtk::{gdk, gio};

/// Intentionally minimal so colors, contrast, and accents come from the system theme.
pub const APP_CSS: &str = r#"
.statusbar {
  padding: 3px 12px;
  border-top: 1px solid alpha(currentColor, 0.10);
}
.statusbar label {
  font-size: 88%;
  opacity: 0.72;
}
.doc-title {
  font-weight: 600;
}
.search-bar {
  padding: 6px 10px;
  border-bottom: 1px solid alpha(currentColor, 0.10);
}
.match-count {
  font-size: 88%;
  opacity: 0.72;
  margin: 0 4px;
}
.popover-heading {
  font-size: 84%;
  font-weight: 600;
  opacity: 0.62;
  padding: 4px 8px 3px 8px;
}
.menu-row {
  padding: 4px 6px;
}
.menu-accel {
  margin-left: 24px;
  opacity: 0.62;
  font-size: 90%;
}
.menu-tools {
  margin: 2px 2px 4px 2px;
}
.menu-switch-row {
  padding: 3px 4px;
}
.menu-sep {
  background-color: alpha(currentColor, 0.16);
  min-height: 1px;
  margin: 5px 2px;
}
.trail-bar {
  padding: 3px 8px;
  border-bottom: 1px solid alpha(currentColor, 0.10);
}
.trail-bar .crumb {
  padding: 2px 8px;
  min-height: 0;
}
.trail-current { font-weight: 600; padding: 2px 8px; }
.trail-caption { opacity: 0.62; font-size: 90%; margin-left: 4px; }
.trail-ahead { opacity: 0.55; }
.trail-sep { opacity: 0.45; }
.toc-row {
  padding: 4px 8px;
}
.toc-h1 { font-weight: 600; }
.toc-h2 { padding-left: 18px; }
.toc-h3 { padding-left: 32px; opacity: 0.88; font-size: 95%; }
.toc-h4 { padding-left: 44px; opacity: 0.78; font-size: 92%; }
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

/// Infers dark mode from the widget's resolved foreground luminance (works with custom themes).
pub fn dark_for(widget: &impl IsA<gtk::Widget>) -> bool {
    let color = foreground(widget);
    let luminance = 0.2126 * color.red() + 0.7152 * color.green() + 0.0722 * color.blue();
    if (0.02..0.98).contains(&luminance) {
        return luminance > 0.5;
    }
    dark()
}

/// Fallback before the first widget is mapped: prefer-dark, theme name, desktop portal.
pub fn dark() -> bool {
    if let Some(settings) = gtk::Settings::default() {
        if settings.is_gtk_application_prefer_dark_theme() {
            return true;
        }
        if settings
            .gtk_theme_name()
            .is_some_and(|name| name.to_lowercase().contains("dark"))
        {
            return true;
        }
    }
    color_scheme_dark().unwrap_or(false)
}

fn color_scheme_dark() -> Option<bool> {
    let source = gio::SettingsSchemaSource::default()?;
    for id in ["org.gnome.desktop.interface", "org.x.apps.portal"] {
        let Some(schema) = source.lookup(id, true) else {
            continue;
        };
        let settings = gio::Settings::new_full(&schema, gio::SettingsBackend::NONE, None);
        if settings
            .settings_schema()
            .is_some_and(|s| s.has_key("color-scheme"))
        {
            return Some(settings.string("color-scheme") == "prefer-dark");
        }
    }
    None
}

pub fn watch(callback: impl Fn() + 'static) {
    let callback = Rc::new(callback);

    if let Some(settings) = gtk::Settings::default() {
        let cb = callback.clone();
        settings.connect_gtk_theme_name_notify(move |_| cb());
    }

    if let Some(source) = gio::SettingsSchemaSource::default() {
        for id in ["org.gnome.desktop.interface", "org.x.apps.portal"] {
            let Some(schema) = source.lookup(id, true) else {
                continue;
            };
            let settings = gio::Settings::new_full(&schema, gio::SettingsBackend::NONE, None);
            let cb = callback.clone();
            settings.connect_changed(Some("color-scheme"), move |_, _| cb());
        }
    }
}

#[allow(deprecated)]
fn foreground(widget: &impl IsA<gtk::Widget>) -> gdk::RGBA {
    widget.as_ref().style_context().color()
}
