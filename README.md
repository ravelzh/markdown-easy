# Markdown Easy

Markdown reader and editor for Linux, written in Rust with GTK4, GtkSourceView 5 and WebKitGTK 6.0.
It opens local `.md` files in a rendered reader view and has a source editor next to it.

![Markdown Easy](assets/screenshot.png)

## Features

- **Reader, split and source view.** Files open in the reader view. The preview is only
  started when it is shown, so pure source editing runs without a WebKit process.
- **Linked documents.** Clicking a link to another local Markdown file opens it in the same
  window. A bar above the document shows the path of followed links, starting with the file
  you opened. Click an entry to jump back; later entries stay until you follow a new link.
  Scroll position is restored and `file.md#heading` jumps to the heading.
- **GitHub Flavored Markdown.** Tables, task lists, footnotes, `[!NOTE]`-style alerts,
  strikethrough, superscript/subscript and syntax-highlighted code blocks with a copy button.
- **Long documents.** Heading outline (`F7`), full page width for wide tables (`F8`),
  search in the rendered view, and the preview updates only changed blocks while you type.
- **Files.** Changes made by other programs are reloaded (unsaved edits are kept).
  Saving is atomic. Print or export to PDF with `Ctrl+P`.
- **System look.** Uses your GTK theme; no libadwaita. Light/dark follows the system or can
  be set manually.
- **Safe preview.** Raw HTML is sanitized and the preview runs with a per-session
  Content Security Policy. Web links open in your browser, other files in their default app.
- **Remote displays.** Under Xephyr, VNC, RDP or SSH X11 forwarding the app switches to
  software rendering. Force it with `--no-gpu`.

Supported file types: `.md`, `.markdown`, `.mdown`, `.mkd`, `.txt`.

## Installation (`.deb`)

For `amd64` on Linux Mint 22+, Ubuntu 24.04+ and Debian 13+
(GTK ≥ 4.12, GtkSourceView ≥ 5.2, WebKitGTK 6.0).
Download the `.deb` and its `.sha256` from [GitHub Releases](https://github.com/ravelzh/markdown-easy/releases):

```bash
sha256sum -c markdown-easy_<version>_amd64.deb.sha256
sudo apt install ./markdown-easy_<version>_amd64.deb
```

Uninstall:

```bash
sudo apt remove markdown-easy
```

## Build from Source

Requires Rust ≥ 1.92 and the GTK4/WebKitGTK development packages:

```bash
sudo apt install libgtk-4-dev libgtksourceview-5-dev libwebkitgtk-6.0-dev pkg-config build-essential
cargo build --release --locked
```

Build a `.deb` into `dist/`:

```bash
./packaging/build-deb.sh
```

## Keyboard Shortcuts

| Shortcut | Action |
|---|---|
| `Ctrl+N` / `Ctrl+O` / `Ctrl+S` / `Ctrl+Shift+S` | New / Open / Save / Save As |
| `Ctrl+1` / `Ctrl+2` / `Ctrl+3` | Source / Split / Reader view (`F9` cycles) |
| `Alt+←` / `Alt+→` | Back / Forward through followed links (also mouse side buttons) |
| `Alt+Home` | Back to the document you started from |
| `F7` (`Ctrl+Shift+O`) | Heading outline |
| `F8` (`Ctrl+Shift+W`) | Full page width on/off |
| `F11` | Fullscreen (`Esc` leaves it in reader view) |
| `Ctrl+F` / `Ctrl+H` | Find / Find & Replace |
| `Ctrl+P` | Print / Export PDF |
| `Ctrl+T` | Theme: System → Dark → Light |
| `Ctrl++` / `Ctrl+-` / `Ctrl+0` | Zoom (50 % – 320 %) |

## Versioning

Releases follow [Semantic Versioning](https://semver.org/). Changes are listed in
[CHANGELOG.md](CHANGELOG.md).

## License

[MIT](LICENSE)
