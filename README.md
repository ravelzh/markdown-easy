# Markdown Easy — schneller, intuitiver Markdown-Reader & Editor für Linux

Ein Fenster, ein Dokument, null Ballast: gebaut in Rust mit **GTK4**, **GtkSourceView 5** und **WebKitGTK 6.0** — bewusst ohne `libadwaita`, damit System-Themes unter Linux Mint / Cinnamon (`Mint-Y`, Custom-Themes wie `RavelOS-HUD-Phosphor`) und unter Wayland unverfälscht erhalten bleiben.

![Markdown Easy unter Linux Mint](docs/screenshot.png)

## Installation

```bash
./install.sh              # baut Release, installiert nach ~/.local/bin + Startmenü-Eintrag
./install.sh --uninstall  # entfernt Binärdatei und Startmenü-Eintrag
```

Das Skript prüft `libgtk-4-dev`, `libgtksourceview-5-dev` und `libwebkitgtk-6.0-dev`, baut mit `cargo build --release` und legt ab:

- `~/.local/bin/markdown-easy`
- `/usr/share/applications/org.ravel.MarkdownEasy.desktop` (Cinnamon-Startmenü „Büro" → „Markdown Easy", ohne `TryExec`, da Cinnamon Einträge mit nicht auflösbarem `TryExec` ausblendet)

Direkt ohne Installation:

```bash
cargo build --release
./target/release/markdown-easy README.md
```

## Architektur (KISS & Performance)

Statt paralleler Renderer gibt es genau **eine** klare Pipeline je Aufgabe:

1. **Verzögerte WebKitGTK-6.0-Vorschau (`src/preview.rs`):** Startet man mit leerem Dokument im Quelltext-Modus, wird überhaupt keine WebView erzeugt (~150 MB RSS). Erst beim Einblenden der Vorschau entsteht die WebView mit `CacheModel::DocumentViewer` und deaktiviertem Audio/Video/WebGL.
2. **Inkrementelles Block-Patching statt Seiten-Reload:** Die HTML-Hülle wird genau einmal geladen. `pulldown-cmark` 0.13 zerlegt das Dokument in Top-Level-Blöcke (`div.md-block`); JavaScript aktualisiert nur veränderte Blöcke. Dadurch flackert nichts, der Scrollstand bleibt stabil und auch horizontale Scrollpositionen in breiten Tabellen bleiben beim Tippen erhalten.
3. **Gecachtes Syntax-Highlighting (`src/markdown.rs`):** `syntect` hebt Codeblöcke in reinem Rust hervor und cacht unveränderte Blöcke nach Hash — selbst ein 330-KB-Dokument mit 2 000 Codeblöcken und Tabellen rendert im Schnitt in **~7,3 ms** (deutlich innerhalb eines 16-ms-Frames).
4. **Zeilengenauer Scroll-Gleichlauf & Lesepositions-Übergabe:** Jeder HTML-Block trägt seine 1-basierte Quellzeile (`data-line`). Im geteilten Modus läuft die Vorschau zeilengenau mit; beim Wechsel zwischen Lesemodus und Quelltext wird die aktuelle Leseposition in beide Richtungen übernommen.
5. **Blockierungsfreies Datei-I/O & Live-Reload (`src/io.rs`):** Lesen und atomares Speichern (`tmp` + `fsync` + `rename`) laufen über `gio::spawn_blocking`. Ein `gio::FileMonitor` lädt extern geänderte Dateien (z. B. durch Git oder Skripte) automatisch nach, solange keine ungespeicherten lokalen Änderungen vorliegen.

## Lesen & Bedienung

Beim Öffnen einer bestehenden Datei startet Markdown Easy direkt im **Lesemodus**:

- **Volle Seitenbreite (`F8` / `Ctrl+Shift+W` oder `↔`-Symbol in der Kopfleiste):** Schaltet jederzeit zwischen ruhiger Lesespalte (`800 px`) und **100 % Fenster-/Vollbildbreite** um — ideal, um im Vollbild (`F11`) große Tabellen oder breite Codeblöcke ohne Umbruch zu überblicken.
- **Vollbild (`F11`):** Blendet die untere Statusleiste für maximale Lesehöhe aus und zeigt in der flachen Kopfleiste direkt neben dem Breiten-Umschalter einen Knopf zum Verlassen des Vollbilds (`Esc` verlässt im Lesemodus ebenfalls das Vollbild).
- **Gliederung (`F7` / `Ctrl+Shift+O`):** Öffnet ein Inhaltsverzeichnis aller `H1`–`H4`-Überschriften und springt weich an die gewählte Stelle (inklusive Cursor-Nachführung im Quelltext).
- **Direkte Lesesuche (`Ctrl+F`):** Sucht im Lesemodus direkt im gerenderten Dokument (mit Trefferzähler und `Aa`-Umschalter), ohne in den Quelltext zu zwingen. `Ctrl+H` öffnet Suchen & Ersetzen (inkl. „Alle ersetzen") in der geteilten Ansicht.
- **Code kopieren & Links:** Jeder Codeblock bietet eine `Kopieren`-Schaltfläche; relative Links auf andere `.md`-Dateien öffnen direkt in Markdown Easy, `#anker`-Links scrollen weich zum Abschnitt, Web-Links öffnen im Systembrowser.
- **Drag & Drop & Drucken/PDF:** Dateien lassen sich per Drag & Drop ins Fenster ziehen; `Ctrl+P` öffnet den nativen GTK-Druck-/PDF-Dialog.

### Tastenkürzel

| Kürzel | Aktion |
|---|---|
| `Ctrl+N` / `Ctrl+O` / `Ctrl+S` / `Ctrl+Shift+S` | Neu / Öffnen / Speichern / Speichern unter |
| `Ctrl+P` | Drucken / als PDF exportieren |
| `Ctrl+1` / `Ctrl+2` / `Ctrl+3` (`F9`) | Quelltext / Geteilte Ansicht / Lesemodus (durchschalten mit `F9`) |
| `F8` / `Ctrl+Shift+W` | Volle Seitenbreite umschalten (Lesespalte ↔ 100 % Breite) |
| `F7` / `Ctrl+Shift+O` | Gliederung (Inhaltsverzeichnis) öffnen |
| `F11` (`Esc` im Lese-Vollbild) | Vollbild umschalten |
| `Ctrl++` / `Ctrl+-` / `Ctrl+0` (`Ctrl`+Mausrad) | Zoom 50 % – 320 % |
| `Ctrl+F` / `Ctrl+H` | Suchen / Suchen & Ersetzen |
| `F3` / `Shift+F3` (`Ctrl+G` / `Ctrl+Shift+G`) | Nächster / vorheriger Treffer |
| `Ctrl+T` | Design durchschalten (System → Dunkel → Hell) |
| `F10` | Drei-Punkte-Menü öffnen |
| `Ctrl+Q` / `Ctrl+W` | Fenster schließen (mit Rückfrage Abbrechen / Verwerfen / Speichern) |

## Unterstütztes Markdown

Parser: `pulldown-cmark` 0.13.6 (CommonMark + GFM-Erweiterungen):

- Überschriften (`ATX`/`Setext`) mit automatischen GitHub-kompatiblen Anker-IDs sowie eigenen `{#anker}`-Attributen
- GFM-Tabellen inkl. Spaltenausrichtung, numerischer Tabellenziffern (`tabular-nums`), Zeilen-Hover und Vollbreiten-Modus
- GFM-Hinweisboxen (`[!NOTE]`, `[!TIP]`, `[!IMPORTANT]`, `[!WARNING]`, `[!CAUTION]`) mit semantischen Farben
- Codeblöcke mit Syntax-Highlighting (`syntect` 5.3, ~200 Sprachen) und Kopieren-Schaltfläche
- Aufgabenlisten, Definitionslisten, Durchstreichen, Hoch-/Tiefstellung (`^x^`, `~x~`)
- Fußnoten (gesammelt am Dokumentende)
- Nackte `http://`- und `https://`-URLs (automatisch verlinkt) sowie `<https://…>`-Autolinks
- Lokale und externe Bilder (aufgelöst relativ zum Dokumentpfad)
- YAML-Frontmatter (erkannt und ausgeblendet) sowie Inline-/Block-Mathe (`$…$`, `$$…$$`)

## Einstellungen & Diagnose

Persistente Ablage unter `$XDG_CONFIG_HOME/markdown-easy/config.ini`:

```ini
full_width=0
gpu=1
height=840
paned=600
theme=system
view=viewer
width=1220
zoom=5
```

Diagnose-Ausgabe für Display-Backend und Renderer:

```bash
MARKDOWN_EASY_DEBUG=1 markdown-easy README.md
```

Benchmark reproduzieren:

```bash
cargo test --release -- --ignored --nocapture bench_render
```

Docker-Build-Prüfung ohne lokale Dev-Pakete:

```bash
docker build -t markdown-dev -f dev/Dockerfile dev
docker run --rm -v "$PWD":/src:ro -w /work markdown-dev bash -c 'cp -r /src/. /work && cargo test && cargo build --release'
```

## Bewusste Grenzen

- **Mathe-Formeln:** `$…$` und `$$…$$` werden sauber als Mathe-Blöcke formatiert, aber ohne schwere MathJax-/KaTeX-Laufzeit gerendert.
- **Dateisystem:** Unterstützt werden lokale Dateipfade (inkl. FUSE-Mounts), keine direkten Remote-`gvfs`-URIs ohne lokalen Pfad.
- **Sehr große Dateien:** Oberhalb von 3 Mio. Zeichen schaltet die Live-Vorschau zugunsten flüssiger Quelltext-Bearbeitung ab.

## Projektstruktur

```text
src/main.rs      CLI (--help, --version), GApplication, globale Tastenkürzel
src/window.rs    Hauptfenster, Lesemodus, Suche/Ersetzen, Gliederung, Vollbild, Drag & Drop
src/preview.rs   Verzögerte WebKitGTK-6.0-Vorschau, Block-Patching, Vollbreite, Drucken
src/markdown.rs  GTK-freier Markdown-Compiler, Anker-Slugs, Autolinks, gecachtes Highlighting
src/io.rs        Asynchrones Lesen, atomares Speichern, FileMonitor (Live-Reload), Recents
src/settings.rs  XDG-Konfiguration (config.ini) inkl. Migration älterer Schlüssel
src/theme.rs     System-Theme-Integration (hell/dunkel per Luminanz, Live-Wechsel)
src/zoom.rs      Browser-Zoomstufen (50 % – 320 %)
install.sh       Release-Build und Installation nach ~/.local
dev/             .desktop-Eintrag und Dockerfile zur Build-Verifikation
```
