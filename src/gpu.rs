//! Automatische GPU-Erkennung und sicherer Software-Fallback (z. B. unter Xephyr,
//! VNC, RDP, SSH-Forwarding oder X11-Servern unter anderem Benutzer).

use std::ffi::{CStr, c_char, c_int, c_void};
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::ptr;
use std::sync::OnceLock;

/// Kommandozeilen-Vorgabe für die GPU-Beschleunigung.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CliOverride {
    Auto,
    ForceGpu,
    ForceSoftware,
}

/// Ergebnis der beim Programmstart getroffenen Renderer-Entscheidung.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct GpuDecision {
    pub active: bool,
    pub fallback_reason: Option<&'static str>,
}

static DECISION: OnceLock<GpuDecision> = OnceLock::new();

#[link(name = "X11")]
unsafe extern "C" {
    fn XOpenDisplay(display_name: *const c_char) -> *mut c_void;
    fn XCloseDisplay(display: *mut c_void) -> c_int;
    fn XQueryExtension(
        display: *mut c_void,
        name: *const c_char,
        major_opcode_return: *mut c_int,
        first_event_return: *mut c_int,
        first_error_return: *mut c_int,
    ) -> c_int;
}

unsafe extern "C" {
    fn geteuid() -> u32;
}

/// Ermittelt einmalig vor `gtk::init()` den geeigneten Grafikmodus und setzt bei
/// Bedarf die nötigen Umgebungsvariablen für GTK4 (`GSK_RENDERER`) und WebKitGTK.
///
/// Muss einthreadig vor dem Start von GTK/GLib aufgerufen werden.
pub fn configure(setting_gpu: bool, cli: CliOverride) -> &'static GpuDecision {
    DECISION.get_or_init(|| {
        let decision = decide(setting_gpu, cli);
        if !decision.active {
            apply_software_env();
        }
        decision
    })
}

/// Ob GPU-Beschleunigung in dieser Sitzung aktiv ist.
pub fn is_active() -> bool {
    DECISION.get().map(|d| d.active).unwrap_or(true)
}

/// Grund für den automatischen oder per CLI erzwungenen Software-Fallback, falls aktiv.
pub fn fallback_reason() -> Option<&'static str> {
    DECISION.get().and_then(|d| d.fallback_reason)
}

fn decide(setting_gpu: bool, cli: CliOverride) -> GpuDecision {
    match cli {
        CliOverride::ForceSoftware => GpuDecision {
            active: false,
            fallback_reason: Some("per --no-gpu deaktiviert"),
        },
        CliOverride::ForceGpu => GpuDecision {
            active: true,
            fallback_reason: None,
        },
        CliOverride::Auto if !setting_gpu => GpuDecision {
            active: false,
            fallback_reason: None,
        },
        CliOverride::Auto => {
            if let Some(renderer) = std::env::var_os("GSK_RENDERER") {
                let is_cairo = renderer.to_string_lossy().eq_ignore_ascii_case("cairo");
                return GpuDecision {
                    active: !is_cairo,
                    fallback_reason: None,
                };
            }
            match detect_software_fallback_reason() {
                Some(reason) => GpuDecision {
                    active: false,
                    fallback_reason: Some(reason),
                },
                None => GpuDecision {
                    active: true,
                    fallback_reason: None,
                },
            }
        }
    }
}

fn apply_software_env() {
    set_env_if_unset("GSK_RENDERER", "cairo");
    set_env_if_unset("WEBKIT_DISABLE_DMABUF_RENDERER", "1");
    set_env_if_unset("WEBKIT_DISABLE_COMPOSITING_MODE", "1");
    set_env_if_unset("LIBGL_ALWAYS_SOFTWARE", "1");
}

fn set_env_if_unset(key: &str, value: &str) {
    if std::env::var_os(key).is_none() {
        // SAFETY: `configure()` läuft einthreadig in `main()` vor GTK/GLib-Start.
        unsafe { std::env::set_var(key, value) };
    }
}

fn detect_software_fallback_reason() -> Option<&'static str> {
    if is_truthy_env("LIBGL_ALWAYS_SOFTWARE") {
        return Some("LIBGL_ALWAYS_SOFTWARE aktiv");
    }

    let wayland_set = std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty());
    let gdk_x11 = std::env::var_os("GDK_BACKEND")
        .is_some_and(|v| v.to_string_lossy().eq_ignore_ascii_case("x11"));
    if wayland_set && !gdk_x11 {
        return None;
    }

    let display = std::env::var("DISPLAY").ok()?;
    if display.is_empty() {
        return None;
    }

    if let Some((host, display_num)) = parse_x11_display(&display) {
        if !host.is_empty() {
            return Some("Remote-X11-Display");
        }
        let socket_path = format!("/tmp/.X11-unix/X{display_num}");
        if let Ok(meta) = std::fs::metadata(Path::new(&socket_path)) {
            let socket_uid = meta.uid();
            // SAFETY: `geteuid()` ist ein thread-sicherer POSIX-Syscall ohne Nebeneffekte.
            let euid = unsafe { geteuid() };
            if socket_uid != 0 && socket_uid != euid {
                return Some("X11-Server läuft unter anderem Benutzer (kein MIT-SHM)");
            }
        }
    }

    if x11_lacks_hardware_dri() {
        return Some("X11-Display ohne Hardware-DRI (z. B. Xephyr/VNC/RDP)");
    }

    None
}

fn is_truthy_env(key: &str) -> bool {
    std::env::var(key)
        .map(|v| {
            matches!(
                v.trim().to_ascii_lowercase().as_str(),
                "1" | "true" | "yes" | "on"
            )
        })
        .unwrap_or(false)
}

/// Zerlegt `DISPLAY` (`[host]:display[.screen]`) in `(host, display_num)`.
fn parse_x11_display(display: &str) -> Option<(&str, &str)> {
    let (host, rest) = display.rsplit_once(':')?;
    let display_num = rest.split('.').next().unwrap_or("");
    if display_num.is_empty() || !display_num.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some((host, display_num))
}

fn x11_lacks_hardware_dri() -> bool {
    // SAFETY: `XOpenDisplay(NULL)` öffnet die Standard-DISPLAY-Verbindung; alle Zeiger
    // werden auf NULL geprüft und anschließend mit `XCloseDisplay` wieder freigegeben.
    unsafe {
        let dpy = XOpenDisplay(ptr::null());
        if dpy.is_null() {
            return false;
        }
        let has_dri3 = has_extension(dpy, c"DRI3");
        let has_dri2 = has_extension(dpy, c"DRI2");
        let has_nv_glx = has_extension(dpy, c"NV-GLX");
        XCloseDisplay(dpy);
        !has_dri3 && !has_dri2 && !has_nv_glx
    }
}

unsafe fn has_extension(dpy: *mut c_void, name: &CStr) -> bool {
    let mut major = 0;
    let mut event = 0;
    let mut error = 0;
    unsafe { XQueryExtension(dpy, name.as_ptr(), &mut major, &mut event, &mut error) != 0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_x11_display_variants() {
        assert_eq!(parse_x11_display(":0"), Some(("", "0")));
        assert_eq!(parse_x11_display(":30"), Some(("", "30")));
        assert_eq!(parse_x11_display(":30.0"), Some(("", "30")));
        assert_eq!(
            parse_x11_display("localhost:10.0"),
            Some(("localhost", "10"))
        );
        assert_eq!(
            parse_x11_display("198.51.100.5:0"),
            Some(("198.51.100.5", "0"))
        );
        assert_eq!(parse_x11_display(""), None);
        assert_eq!(parse_x11_display(":abc"), None);
    }
}
