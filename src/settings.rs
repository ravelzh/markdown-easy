//! Winzige Persistenz ohne GSettings-Schema und ohne zusätzliche Crates.
//!
//! Format: `key=value` pro Zeile in `$XDG_CONFIG_HOME/markdown-editor/config.ini`.

use std::collections::HashMap;
use std::path::PathBuf;

use crate::zoom::{DEFAULT_LEVEL, STEPS};

pub struct Settings {
    path: PathBuf,
    values: HashMap<String, String>,
    pub zoom: usize,
    pub preview: bool,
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
            preview: true,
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
        settings.preview = settings.get_bool("preview").unwrap_or(settings.preview);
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
        self.store("preview", if self.preview { "1" } else { "0" }.to_string());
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

    fn get_bool(&self, key: &str) -> Option<bool> {
        self.get(key)
            .map(|value| matches!(value, "1" | "true" | "yes" | "on"))
    }
}

fn config_path() -> PathBuf {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("markdown-easy").join("config.ini")
}
