//! Asynchrones Datei-I/O, atomares Speichern, Dateiüberwachung und Zuletzt-Liste.

use std::cell::{Cell, RefCell};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use gtk::prelude::*;
use gtk::{gio, glib};

pub const SUPPORTED_PATTERNS: [&str; 5] = ["*.md", "*.markdown", "*.mdown", "*.mkd", "*.txt"];

/// Liest eine Datei blockierungsfrei im Hintergrund-Pool von GIO.
pub fn read_file_async(path: PathBuf, done: impl FnOnce(std::io::Result<String>) + 'static) {
    glib::spawn_future_local(async move {
        let result = gio::spawn_blocking(move || {
            std::fs::read(&path).map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
        })
        .await
        .unwrap_or_else(|_| Err(std::io::Error::other("Hintergrund-Lesen abgebrochen")));
        done(result);
    });
}

/// Speichert eine Datei atomar (`tmp` + `fsync` + `rename`) ohne UI-Blockade.
pub fn write_file_async(
    path: PathBuf,
    data: Vec<u8>,
    done: impl FnOnce(std::io::Result<()>) + 'static,
) {
    glib::spawn_future_local(async move {
        let result = gio::spawn_blocking(move || write_atomic(&path, &data))
            .await
            .unwrap_or_else(|_| Err(std::io::Error::other("Hintergrund-Schreiben abgebrochen")));
        done(result);
    });
}

fn write_atomic(path: &Path, data: &[u8]) -> std::io::Result<()> {
    let directory = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_else(|| "dokument.md".to_string());
    let temporary = directory.join(format!(".{name}.tmp.{}", std::process::id()));

    {
        let mut file = std::fs::File::create(&temporary)?;
        file.write_all(data)?;
        file.sync_all()?;
    }
    if let Ok(metadata) = std::fs::metadata(path) {
        let _ = std::fs::set_permissions(&temporary, metadata.permissions());
    }
    std::fs::rename(&temporary, path)?;
    if let Ok(handle) = std::fs::File::open(&directory) {
        let _ = handle.sync_all();
    }
    Ok(())
}

/// Überwacht die aktuell geöffnete Datei auf Änderungen durch externe Programme
/// (z. B. Git, Skripte oder externe Editoren) und koalesziert schnelle Folge-Events.
pub struct FileWatcher {
    monitor: RefCell<Option<gio::FileMonitor>>,
    pending: Rc<Cell<bool>>,
}

impl FileWatcher {
    pub fn new() -> Self {
        FileWatcher {
            monitor: RefCell::new(None),
            pending: Rc::new(Cell::new(false)),
        }
    }

    pub fn clear(&self) {
        if let Some(monitor) = self.monitor.borrow_mut().take() {
            monitor.cancel();
        }
        self.pending.set(false);
    }

    pub fn watch(&self, path: &Path, on_change: impl Fn(PathBuf) + 'static) {
        self.clear();
        let file = gio::File::for_path(path);
        let Ok(monitor) =
            file.monitor_file(gio::FileMonitorFlags::WATCH_MOVES, gio::Cancellable::NONE)
        else {
            return;
        };

        let watched = path.to_path_buf();
        let pending = self.pending.clone();
        let on_change = Rc::new(on_change);

        monitor.connect_changed(move |_, _, _, event| {
            use gio::FileMonitorEvent as E;
            if !matches!(
                event,
                E::Changed | E::ChangesDoneHint | E::Created | E::MovedIn | E::Renamed
            ) {
                return;
            }
            if pending.replace(true) {
                return;
            }
            let pending_inner = pending.clone();
            let cb = on_change.clone();
            let target = watched.clone();
            glib::timeout_add_local_once(Duration::from_millis(120), move || {
                pending_inner.set(false);
                if target.is_file() {
                    cb(target);
                }
            });
        });

        *self.monitor.borrow_mut() = Some(monitor);
    }
}

/// Basis-URI für relative Bilder/Links: das Elternverzeichnis der Datei mit `/`.
pub fn base_uri(path: &Path) -> Option<String> {
    let directory = path.parent()?;
    let uri = gio::File::for_path(directory).uri().to_string();
    Some(if uri.ends_with('/') {
        uri
    } else {
        format!("{uri}/")
    })
}

pub fn mark_recent(path: &Path) {
    let uri = gio::File::for_path(path).uri();
    gtk::RecentManager::default().add_item(uri.as_str());
}

pub fn recent_files(limit: usize) -> Vec<(String, PathBuf)> {
    gtk::RecentManager::default()
        .items()
        .into_iter()
        .filter(|info| info.exists())
        .filter_map(|info| {
            let path = gio::File::for_uri(&info.uri()).path()?;
            is_markdown_path(&path).then(|| (info.display_name().to_string(), path))
        })
        .take(limit)
        .collect()
}

pub fn is_markdown_path(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            matches!(
                ext.to_ascii_lowercase().as_str(),
                "md" | "markdown" | "mdown" | "mkd" | "txt"
            )
        })
}
