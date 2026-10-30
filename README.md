# Markdown Easy — minimaler Markdown-Editor für Linux Mint

Ein Fenster, ein Dokument, kein Schnickschnack. Rust + GTK4 + GtkSourceView,
Vorschau **ohne WebView**. Gebaut für Mint 22.3 (Cinnamon/X11) und Wayland-fest.

![Markdown Easy unter Linux Mint](docs/screenshot.png)

## Installieren

```bash
./install.sh              # baut Release, installiert nach ~/.local, Startmenü-Eintrag
./install.sh --uninstall  # wieder entfernen
```

Das Skript installiert bei Bedarf `libgtk-4-dev` und `libgtksourceview-5-dev`
(sudo-Passwort), baut mit `cargo build --release` und legt ab:

- `~/.local/bin/markdown-easy`
- `~/.local/share/applications/org.ravel.MarkdownEasy.desktop` (Startmenü: „Markdown Easy")

Ohne Skript: `cargo build --release && ./target/release/markdown-easy datei.md`.

## Stack-Entscheidung (und was verworfen wurde)

| Option | Speicher / Start | Zoom | Systemintegration | Urteil |
|---|---|---|---|---|
| **GTK4 + GtkSourceView** (gewählt) | ~155 MB RSS, <0,3 s Start | `font-size` per CSS je View | System-Theme, IME, a11y, Wayland automatisch | ✔ |
| GTK4 + WebKit-Preview (Apostrophe-Ansatz) | +150–300 MB, HTML-Neuparse je Tastendruck | indirekt (JS/CSS-Inject) | wie oben | ✘ Ursache für Flackern |
| iced / egui / wgpu + eigener Textrenderer | am wenigsten RAM, meiste Kontrolle | volle Kontrolle | keine IME-/a11y-Integration, Wochen Arbeit | ✘ für einen Notiz-Editor |
| Tauri / Electron | 200–400 MB, Node-Runtime | einfach | fremd im System | ✘ |

Zwei bewusste Entscheidungen:

- **Kein libadwaita.** Adwaita überschreibt Theme und Farben — auf Mint sähe die App
  nach GNOME aus. Reines GTK4 erbt das System-Theme (hier `RavelOS-HUD-Phosphor`)
  inklusive Schrift, Farben und Akzent. Kosten: Headerbar, Dialoge und Menüs sind
  handgebaut statt Adwaita-Fertigteile.
- **Kein HTML-Renderer.** `pulldown-cmark` liefert Events, die direkt zu GTK-Text-Tags
  werden. Damit entfallen WebKit, JavaScript und der komplette HTML-Parsepfad.

### Theme folgt dem System — auch zur Laufzeit

Hell/Dunkel wird nicht am Theme-Namen geraten, sondern an der tatsächlich
aufgelösten Vordergrundfarbe gemessen (`theme::dark_for`, Luminanz). Grund: bei
eigenen Themes passen Theme-Name und Portal-Einstellung (`prefer-light`) oft nicht
zusammen. Wechselt das Theme oder `color-scheme`, werden Syntax-Schema und
Vorschaufarben sofort nachgezogen, ohne Neustart.

## Performance-Design

1. **Vorschau patcht statt neu zu bauen** (`src/preview.rs`):
   Markdown → `Vec<Line>` (Text + Inline-Runs + Blockstil). Beim Tippen werden
   gemeinsames Präfix und Suffix der Zeilenliste verglichen; nur das Delta wird per
   `delete`/`insert` in den Puffer geschrieben und neu getaggt. Kein Flackern, weil
   das Widget nie neu aufgebaut wird und der Scrollstand erhalten bleibt.
2. **Koaleszierend statt debounced** (`schedule_preview`): ein Render pro 16-ms-Fenster,
   nicht „erst wenn man aufhört zu tippen“. Maximale Latenz 16 ms.
3. **Zoom über einen CSS-Provider pro View** (`src/zoom.rs`): Browser-Stufen
   50–320 %, skaliert Editor *und* Vorschau, `Ctrl`+`+`/`-`/`0` und `Ctrl`+Mausrad.
4. **Speichern atomar im Thread** (`write_atomic`): temporäre Datei + `fsync` + `rename`,
   Rechte werden übernommen. Kein UI-Stall, kein halb geschriebenes Dokument.
5. **Speicherdeckel statt Wachstum**: Undo-Historie auf 1000 Stufen begrenzt,
   Vorschau schaltet ab 1,5 Mio. Zeichen ab, Undo-Stack wird beim Laden verworfen.

## Einstellungen

`$XDG_CONFIG_HOME/markdown-easy/config.ini` (wird beim Beenden geschrieben):

```ini
preview=1   # Vorschau standardmäßig an
zoom=5      # Index in die Zoom-Stufen, 5 = 100 %
width=1180
height=820
paned=620
```

Die Vorschau lässt sich zusätzlich jederzeit über `F9`, den Kopfleisten-Knopf oder
das Menü (Haken bei „Vorschau") umschalten; der Zustand wird gespeichert.

## Gemessen (Zielsystem: Ryzen AI 9 HX 370 / Radeon 890M, Mint 22.3, Release)

| Szenario | GL-Renderer (Standard) | `GSK_RENDERER=cairo` |
|---|---|---|
| leeres Dokument | 155 MB | 127 MB |
| 1,8 MB Markdown (Vorschau ab 1,5 Mio. Zeichen aus) | 169 MB | 160 MB |

Binary 948 KB, Release-Build ~66 s. Die GTK4-Basis (GTK, GtkSourceView-Sprachdateien,
Fonts, Mesa) dominiert; das Dokument selbst kostet ~2–3× seiner Dateigröße.
Wer RAM spart: `GSK_RENDERER=cairo markdown-easy` (~25 MB weniger, Software-Rasterung,
etwas weniger flüssiges Scrollen). Selbst messen:
`grep VmRSS /proc/$(pgrep -x markdown-easy)/status`.

Build ohne Dev-Pakete im Host verifizieren:

```bash
docker build -t markdown-dev -f dev/Dockerfile dev
docker run --rm -v "$PWD":/src:ro -w /work markdown-dev bash -c 'cp -r /src/. /work && cargo test && cargo build --release'
```

## Bedienung

| Kürzel | Aktion |
|---|---|
| `Ctrl+N` / `Ctrl+O` / `Ctrl+S` / `Ctrl+Shift+S` | Neu / Öffnen / Speichern / Speichern unter |
| `Ctrl++` / `Ctrl+-` / `Ctrl+0` | Zoom (auch `Ctrl`+Mausrad) |
| `F9` | Vorschau ein/aus |
| `F11` | Vollbild |
| `Ctrl+Q` | Beenden (mit Rückfrage bei Änderungen) |

Diagnose: `MARKDOWN_EASY_DEBUG=1 markdown-easy datei.md` schreibt Theme- und
Schema-Erkennung nach stderr.

## Bewusste Grenzen (v0.1)

- Tabellen: Zellen als Text mit `│`-Trennern, keine Spaltenbreiten.
- Bilder werden als `[Bild]` markiert, nicht angezeigt.
- Keine Suche, kein Ersetzen.
- Scroll-Gleichlauf ist anteilig (Faktor), nicht zeilengenau.
- Änderungen durch fremde Programme werden nicht erkannt.
- Nur lokale Pfade (kein `gvfs`-URI ohne FUSE-Mount).

## Roadmap (nach Nutzen/Aufwand)

1. Suchen/Ersetzen über `GtkSourceSearchContext` (inkrementell, C-seitig).
2. „Speichern und schließen" im Änderungsdialog.
3. Drag & Drop von Dateien aufs Fenster.
4. Bilder und Tabellen nativ: `GtkTextChildAnchor` + `GtkPicture`/`GtkGrid`.
5. Inkrementelles Parsen (Block-Cache mit Zeilen-Index statt Vollparse).
6. Fokusmodus ohne Chrome (Headerbar ausblenden + eigener Ziehbereich).
7. Eigenes schlankes Style-Scheme statt `classic`/`oblivion`.

## Wayland

GTK4 wählt das Backend selbst, der Code enthält keine X11-Aufrufe. Prüfen mit
`GDK_BACKEND=wayland ./target/release/markdown-easy`. Cinnamon in Mint 22.3 ist
X11-only; sobald Mint auf Wayland umstellt, folgt die App ohne Änderung —
inklusive Fractional-Scaling.

## Struktur

```
src/main.rs      GApplication, globale Kürzel, --version
src/window.rs    Fenster, Aktionen, Dokument-Lebenszyklus, Thread-I/O
src/preview.rs   Markdown → Zeilen/Runs → Puffer-Patch
src/zoom.rs      Zoom-Stufen, CSS-Provider je View
src/settings.rs  config.ini in $XDG_CONFIG_HOME/markdown-easy
src/theme.rs     App-CSS, Theme-Erkennung hell/dunkel, Live-Wechsel
install.sh       Build + Installation nach ~/.local
dev/Dockerfile   Build-Verifikation ohne Host-Dev-Pakete
dev/org.ravel.MarkdownEasy.desktop
```
