//! HTML shell (nonce-CSP) and reading CSS, built from embedded asset templates.

const SHELL: &str = include_str!("shell.html");
const SCRIPT: &str = include_str!("shell.js");
const STYLE: &str = include_str!("style.css");

/// Builds the shell page; the inline script only runs via a fresh per-call CSP nonce.
pub(super) fn shell_html(css: &str, base_uri: &str, full_width: bool) -> String {
    let body_class = if full_width { "full-width" } else { "" };
    let nonce = generate_csp_nonce();
    SHELL
        .replace("$SCRIPT$", SCRIPT)
        .replace("$CSS$", css)
        .replace("$BODY_CLASS$", body_class)
        .replace("$NONCE$", &nonce)
        // Last: file paths may contain `$` (GIO does not escape it) and must not expand tokens.
        .replace("$BASE$", base_uri)
}

fn generate_csp_nonce() -> String {
    use std::collections::hash_map::RandomState;
    use std::hash::BuildHasher;
    use std::time::{SystemTime, UNIX_EPOCH};

    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let marker: u8 = 0;
    let addr = (&marker as *const u8) as usize;
    let h1 = RandomState::new().hash_one((nanos, addr));
    let h2 = RandomState::new().hash_one((addr, nanos));
    format!("{h1:016x}{h2:016x}")
}

/// Reading CSS with theme colors substituted into the template placeholders.
pub(super) fn style(dark: bool, background: &str, foreground: &str) -> String {
    let (muted, border, subtle_bg, code_bg, link, row_hover, flash_bg) = if dark {
        (
            "rgba(255,255,255,0.64)",
            "rgba(255,255,255,0.14)",
            "rgba(255,255,255,0.06)",
            "rgba(0,0,0,0.28)",
            "#78aeed",
            "rgba(255,255,255,0.055)",
            "rgba(120,174,237,0.22)",
        )
    } else {
        (
            "#57606a",
            "rgba(31,35,40,0.14)",
            "rgba(31,35,40,0.05)",
            "rgba(31,35,40,0.04)",
            "#0969da",
            "rgba(31,35,40,0.045)",
            "rgba(9,105,218,0.14)",
        )
    };

    STYLE
        .replace("$BG$", background)
        .replace("$FG$", foreground)
        .replace("$MUTED$", muted)
        .replace("$BORDER$", border)
        .replace("$SUBTLE$", subtle_bg)
        .replace("$CODEBG$", code_bg)
        .replace("$LINK$", link)
        .replace("$ROW_HOVER$", row_hover)
        .replace("$FLASH$", flash_bg)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base_path_with_token_names_is_inserted_verbatim() {
        let base = "file:///tmp/$CSS$/$NONCE$/";
        let html = shell_html("p{}", base, false);
        assert!(html.contains(&format!("<base href=\"{base}\">")));
    }

    #[test]
    fn shell_script_runs_only_via_nonce() {
        let html = shell_html("body{}", "file:///tmp/", false);
        let nonce = html
            .split("script-src 'nonce-")
            .nth(1)
            .and_then(|rest| rest.split('\'').next())
            .expect("CSP nonce");
        assert_eq!(nonce.len(), 32);
        assert!(html.contains(&format!("<script nonce=\"{nonce}\">")));
        assert_eq!(html.matches("<script").count(), 1);
        assert!(!html.contains("script-src 'unsafe-inline'"));
        assert!(html.contains("window.__patch"));
    }

    #[test]
    fn templates_have_no_leftover_placeholders() {
        let html = shell_html(&style(true, "#000", "#fff"), "file:///", true);
        for token in [
            "$SCRIPT$",
            "$BASE$",
            "$CSS$",
            "$BODY_CLASS$",
            "$NONCE$",
            "$BG$",
            "$FLASH$",
        ] {
            assert!(!html.contains(token), "unreplaced {token}");
        }
        assert!(html.contains("<body class=\"full-width\">"));
    }

    #[test]
    fn nonce_differs_per_shell() {
        assert_ne!(generate_csp_nonce(), generate_csp_nonce());
    }
}
