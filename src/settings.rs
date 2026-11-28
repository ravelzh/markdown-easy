//! Schlanke Persistenz ohne GSettings-Schema und ohne zusätzliche Crates.
//!
//! Format: `key=value` pro Zeile in `$XDG_CONFIG_HOME/markdown-easy/config.ini`.

use std::collections::HashMap;
use std::path::PathBuf;

use crate::zoom::{DEFAULT_LEVEL, STEPS};

/// Ansicht eines Dokuments.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ViewMode {
    Editor,
    Split,
    Viewer,
}

impl ViewMode {
    pub const ALL: [ViewMode; 3] = [ViewMode::Editor, ViewMode::Split, ViewMode::Viewer];

    pub fn as_str(self) -> &'static str {
        match self {
            ViewMode::Editor => "editor",
            ViewMode::Split => "split",
            ViewMode::Viewer => "viewer",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|mode| mode.as_str() == value)
    }

    pub fn tooltip(self) -> &'static str {
        match self {
            ViewMode::Editor => "Quelltext bearbeiten (Ctrl+1)",
            ViewMode::Split => "Quelltext und Vorschau nebeneinander (Ctrl+2)",
            ViewMode::Viewer => "Lesemodus (Ctrl+3)",
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            ViewMode::Editor => "text-editor-symbolic",
            ViewMode::Split => "view-dual-symbolic",
            ViewMode::Viewer => "view-reveal-symbolic",
        }
    }

    pub fn index(self) -> usize {
        match self {
            ViewMode::Editor => 0,
            ViewMode::Split => 1,
            ViewMode::Viewer => 2,
        }
    }

    pub fn next(self) -> Self {
        match self {
            ViewMode::Editor => ViewMode::Split,
            ViewMode::Split => ViewMode::Viewer,
            ViewMode::Viewer => ViewMode::Editor,
        }
    }

    pub fn shows_editor(self) -> bool {
        self != ViewMode::Viewer
    }

    pub fn shows_preview(self) -> bool {
        self != ViewMode::Editor
    }
}

/// Farbschema: dem System folgen oder explizit erzwingen.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ThemeMode {
    System,
    Dark,
    Light,
}

impl ThemeMode {
    pub const ALL: [ThemeMode; 3] = [ThemeMode::System, ThemeMode::Dark, ThemeMode::Light];

    pub fn as_str(self) -> &'static str {
        match self {
            ThemeMode::System => "system",
            ThemeMode::Dark => "dark",
            ThemeMode::Light => "light",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|mode| mode.as_str() == value)
    }

    pub fn label(self) -> &'static str {
        match self {
            ThemeMode::System => "System",
            ThemeMode::Dark => "Dunkel",
            ThemeMode::Light => "Hell",
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            ThemeMode::System => "preferences-system-symbolic",
            ThemeMode::Dark => "weather-clear-night-symbolic",
            ThemeMode::Light => "weather-clear-symbolic",
        }
    }
}

pub struct Settings {
    path: PathBuf,
    pub zoom: usize,
    pub view: ViewMode,
    pub theme: ThemeMode,
    /// Volle Seitenbreite statt begrenzter Lesespalte (ideal für breite Tabellen).
    pub full_width: bool,
    /// GPU-Beschleunigung für GTK und WebKit.
    pub gpu: bool,
    pub width: i32,
    pub height: i32,
    pub paned: i32,
}

impl Settings {
    pub fn load() -> Self {
        Self::load_from(config_path())
    }

    fn load_from(path: PathBuf) -> Self {
        let mut settings = Settings {
            path,
            zoom: DEFAULT_LEVEL,
            view: ViewMode::Viewer,
            theme: ThemeMode::System,
            full_width: false,
            gpu: true,
            width: 1220,
            height: 840,
            paned: 600,
        };

        let Ok(text) = std::fs::read_to_string(&settings.path) else {
            return settings;
        };
        let map = parse_ini(&text);

        if let Some(zoom) = map.get("zoom").and_then(|v| v.parse::<usize>().ok()) {
            settings.zoom = zoom.min(STEPS.len() - 1);
        }
        settings.view = map
            .get("view")
            .and_then(|v| ViewMode::parse(v))
            .or_else(|| {
                map.get("preview").map(|v| {
                    if parse_bool(v) {
                        ViewMode::Split
                    } else {
                        ViewMode::Editor
                    }
                })
            })
            .unwrap_or(settings.view);
        if let Some(theme) = map.get("theme").and_then(|v| ThemeMode::parse(v)) {
            settings.theme = theme;
        }
        if let Some(fw) = map.get("full_width") {
            settings.full_width = parse_bool(fw);
        }
        if let Some(gpu) = map.get("gpu") {
            settings.gpu = parse_bool(gpu);
        }
        if let Some(w) = map.get("width").and_then(|v| v.parse::<i32>().ok()) {
            settings.width = w.clamp(480, 8000);
        }
        if let Some(h) = map.get("height").and_then(|v| v.parse::<i32>().ok()) {
            settings.height = h.clamp(360, 5000);
        }
        if let Some(p) = map.get("paned").and_then(|v| v.parse::<i32>().ok()) {
            settings.paned = p.max(180);
        }
        settings
    }

    pub fn save(&self) {
        if let Some(dir) = self.path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let body = format!(
            "# Markdown Easy – Einstellungen\n\
             full_width={}\n\
             gpu={}\n\
             height={}\n\
             paned={}\n\
             theme={}\n\
             view={}\n\
             width={}\n\
             zoom={}\n",
            u8::from(self.full_width),
            u8::from(self.gpu),
            self.height,
            self.paned,
            self.theme.as_str(),
            self.view.as_str(),
            self.width,
            self.zoom,
        );
        let _ = std::fs::write(&self.path, body);
    }
}

fn parse_ini(text: &str) -> HashMap<&str, &str> {
    let mut map = HashMap::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with('[') {
            continue;
        }
        if let Some((key, value)) = line.split_once('=') {
            map.insert(key.trim(), value.trim());
        }
    }
    map
}

fn parse_bool(value: &str) -> bool {
    matches!(value, "1" | "true" | "yes" | "on")
}

fn config_path() -> PathBuf {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("markdown-easy").join("config.ini")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_legacy_migration() {
        let tmp = std::env::temp_dir().join(format!("md-easy-test-{}.ini", std::process::id()));
        std::fs::write(&tmp, "preview=1\nfull_width=1\nzoom=99\nrenderer=native\n").unwrap();

        let loaded = Settings::load_from(tmp.clone());
        assert_eq!(loaded.view, ViewMode::Split);
        assert!(loaded.full_width);
        assert_eq!(loaded.zoom, STEPS.len() - 1);

        loaded.save();
        let saved_text = std::fs::read_to_string(&tmp).unwrap();
        assert!(!saved_text.contains("renderer="));
        assert!(saved_text.contains("full_width=1"));
        assert!(saved_text.contains("view=split"));
        let _ = std::fs::remove_file(&tmp);
    }
}
