# Markdown Easy

Fast, distraction-free Markdown reader and editor for Linux built in Rust with **GTK4**, **GtkSourceView 5**, and **WebKitGTK 6.0**.
Designed for reading and editing local `.md` files with native speed, low memory usage, and zero theme overrides.

![Markdown Easy](assets/screenshot.png)

## Why Markdown Easy?

- **Native & lightweight (no Electron, no `libadwaita`):** Ships as a ~3.2 MB binary (~1.2 MB `.deb`) and follows your actual GTK, Cinnamon, or Wayland theme instead of forcing Adwaita styling or bundling Chromium.
- **Lazy preview (`0 MB` WebKit when editing source):** Opening an empty document in source mode never spawns a WebView process; WebKitGTK initializes only when the preview is shown.
- **Flicker-free incremental patching:** Only modified top-level blocks (`div.md-block`) are swapped in the DOM, keeping vertical and horizontal scroll positions (even inside wide tables) intact while typing. Code blocks use `syntect` with block hashing.
- **Built for reading large docs:** Files open directly in reader mode. Press `F8` to toggle 100% full width for wide tables and code blocks, `F7` for the heading outline, and `Ctrl+F` to search directly inside the rendered view. External file changes reload automatically, and Xephyr/VNC/RDP sessions fall back to software rendering automatically.
- **Complete GFM & safe previewing:** Tables, `[!NOTE]`/`[!WARNING]` alerts, task lists, footnotes, superscript/subscript, ~200 languages with one-click copy buttons, local `.md` link navigation, drag & drop, native PDF export (`Ctrl+P`), raw HTML sanitization, and a strict per-session CSP.

## Installation (`.deb`)

Built for `amd64` on **Linux Mint 22+**, **Ubuntu 24.04+**, and **Debian 13+** (GTK ≥ 4.12, GtkSourceView 5 ≥ 5.2, WebKitGTK 6.0). Download the `.deb` package (and optional `.sha256`) from [GitHub Releases](https://github.com/ravelzh/markdown-easy/releases):

```bash
sha256sum -c markdown-easy_<version>_amd64.deb.sha256   # optional
sudo apt install ./markdown-easy_<version>_amd64.deb
```

Uninstall:

```bash
sudo apt remove markdown-easy
```

## Build from Source / Local `.deb`

Requires Rust ≥ 1.92 and GTK4/WebKitGTK development headers:

```bash
sudo apt install libgtk-4-dev libgtksourceview-5-dev libwebkitgtk-6.0-dev pkg-config build-essential
cargo build --release --locked
```

Or build a `.deb` package directly into `dist/`:

```bash
./packaging/build-deb.sh
```

## Keyboard Shortcuts

| Shortcut | Action |
|---|---|
| `Ctrl+N` / `Ctrl+O` / `Ctrl+S` / `Ctrl+Shift+S` | New / Open / Save / Save As |
| `Ctrl+1` / `Ctrl+2` / `Ctrl+3` (`F9`) | Source / Split / Reader mode (`F9` cycles) |
| `F8` (`Ctrl+Shift+W`) | Toggle full page width (`800 px` column ↔ `100%`) |
| `F7` (`Ctrl+Shift+O`) | Document outline (headings `H1`–`H4`) |
| `F11` (`Esc` in reader fullscreen) | Toggle fullscreen |
| `Ctrl+F` / `Ctrl+H` | Find / Find & Replace |
| `Ctrl+P` | Print / Export PDF |
| `Ctrl+T` | Cycle theme (System → Dark → Light) |
| `Ctrl++` / `Ctrl+-` / `Ctrl+0` | Zoom (`50%` – `320%`) |

## License

[MIT](LICENSE)
