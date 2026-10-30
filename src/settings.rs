//! Winzige Persistenz ohne GSettings-Schema und ohne zusätzliche Crates.
//!
//! Format: `key=value` pro Zeile in `$XDG_CONFIG_HOME/markdown-easy/config.ini`.

use std::collections::HashMap;
use std::path::PathBuf;

use crate::zoom::{DEFAULT_LEVEL, STEPS};

/// Ansicht beim Öffnen eines Dokuments.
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
            ViewMode::Editor => "Nur Quelltext",
            ViewMode::Split => "Quelltext und Vorschau",
            ViewMode::Viewer => "Nur Vorschau",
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

/// Wer rendert die Vorschau?
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Renderer {
    /// HTML in WebKitGTK (wie Apostrophe) – volle CSS-Treue.
    Web,
    /// Natives GtkTextView – weniger Speicher, keine Bilder.
    Native,
}

impl Renderer {
    pub fn as_str(self) -> &'static str {
        match self {
            Renderer::Web => "web",
            Renderer::Native => "native",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "web" | "html" | "webkit" => Some(Renderer::Web),
            "native" | "gtk" => Some(Renderer::Native),
            _ => None,
        }
    }
}

/// Design: dem System folgen oder es erzwingen.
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
    values: HashMap<String, String>,
    pub zoom: usize,
    pub view: ViewMode,
    pub theme: ThemeMode,
    pub renderer: Renderer,
    /// GPU-Beschleunigung (GTK-Renderer und WebKit).
    pub gpu: bool,
    pub width: i32,
    pub height: i32,
    pub paned: i32,
}

impl Settings {
    pub fn load() -> Self {
        let path = config_path();
        let mut settings = Settings {
            path,
            values: HashMap::new(),
            zoom: DEFAULT_LEVEL,
            // Beim Öffnen eines Dokuments startet Markdown Easy in der Ansicht.
            view: ViewMode::Viewer,
            theme: ThemeMode::System,
            renderer: Renderer::Web,
            gpu: true,
            width: 1180,
            height: 820,
            paned: 620,
        };

        let Ok(text) = std::fs::read_to_string(&settings.path) else {
            return settings;
        };

        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with('[') {
                continue;
            }
            if let Some((key, value)) = line.split_once('=') {
                settings
                    .values
                    .insert(key.trim().to_string(), value.trim().to_string());
            }
        }

        settings.zoom = settings
            .get_usize("zoom")
            .unwrap_or(settings.zoom)
            .min(STEPS.len() - 1);
        settings.view = settings
            .get("view")
            .and_then(ViewMode::parse)
            // Migration: alte Versionen kannten nur preview=0/1
            .or_else(|| {
                settings.get("preview").map(|value| {
                    if matches!(value, "1" | "true" | "yes" | "on") {
                        ViewMode::Split
                    } else {
                        ViewMode::Editor
                    }
                })
            })
            .unwrap_or(settings.view);
        settings.theme = settings
            .get("theme")
            .and_then(ThemeMode::parse)
            .unwrap_or(settings.theme);
        settings.renderer = settings
            .get("renderer")
            .and_then(Renderer::parse)
            .unwrap_or(settings.renderer);
        settings.gpu = settings
            .get("gpu")
            .map(|value| matches!(value, "1" | "true" | "yes" | "on"))
            .unwrap_or(settings.gpu);
        settings.width = settings
            .get_i32("width")
            .unwrap_or(settings.width)
            .clamp(480, 8000);
        settings.height = settings
            .get_i32("height")
            .unwrap_or(settings.height)
            .clamp(360, 5000);
        settings.paned = settings.get_i32("paned").unwrap_or(settings.paned).max(160);
        settings
    }

    pub fn save(&mut self) {
        self.store("zoom", self.zoom.to_string());
        self.store("view", self.view.as_str().to_string());
        self.store("theme", self.theme.as_str().to_string());
        self.store("renderer", self.renderer.as_str().to_string());
        self.store("gpu", if self.gpu { "1" } else { "0" }.to_string());
        self.store("width", self.width.to_string());
        self.store("height", self.height.to_string());
        self.store("paned", self.paned.to_string());

        if let Some(dir) = self.path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let mut body = String::from("# Markdown Easy – Einstellungen\n");
        let mut keys: Vec<&String> = self.values.keys().collect();
        keys.sort();
        for key in keys {
            if let Some(value) = self.values.get(key) {
                body.push_str(key);
                body.push('=');
                body.push_str(value);
                body.push('\n');
            }
        }
        let _ = std::fs::write(&self.path, body);
    }

    fn store(&mut self, key: &str, value: String) {
        self.values.insert(key.to_string(), value);
    }

    fn get(&self, key: &str) -> Option<&str> {
        self.values.get(key).map(String::as_str)
    }

    fn get_usize(&self, key: &str) -> Option<usize> {
        self.get(key).and_then(|value| value.parse().ok())
    }

    fn get_i32(&self, key: &str) -> Option<i32> {
        self.get(key).and_then(|value| value.parse().ok())
    }
}

fn config_path() -> PathBuf {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("markdown-easy").join("config.ini")
}
