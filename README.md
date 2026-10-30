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
- `/usr/share/applications/org.ravel.MarkdownEasy.desktop` (Startmenü „Büro" → „Markdown Easy")

Der Startmenü-Eintrag landet bewusst systemweit: das Cinnamon-Menü auf Mint 22.3
indexiert `~/.local/share/applications` nicht zuverlässig. Und er enthält **kein
`TryExec`** — Mint blendet Einträge aus, deren `TryExec`-Prüfung es nicht auflösen
kann (beides hier reproduziert und verifiziert).

Ohne Skript: `cargo build --release && ./target/release/markdown-easy datei.md`.

## Stack-Entscheidung (und was verworfen wurde)

| Option | Speicher / Start | Zoom | Systemintegration | Urteil |
|---|---|---|---|---|
| **GTK4 + GtkSourceView** (gewählt) | ~155 MB RSS, ~0,4 s Start | `font-size` per CSS je View | System-Theme, IME, a11y, Wayland automatisch | ✔ |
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

### Ansicht und Design

Beim Öffnen einer Datei startet Markdown Easy in der **Ansicht** (nur Vorschau).
In der Kopfleiste sitzt ein Dreifach-Umschalter als **Icon-Schieberegler**
(Stift = Editor, zwei Flächen = Beide, Auge = Ansicht) mit Tooltips:
`F9` schaltet durch, `Ctrl+1` / `Ctrl+2` / `Ctrl+3` wählen direkt. Die Wahl wird
gespeichert. Ein leeres Dokument (Start ohne Datei, `Ctrl+N`) beginnt immer im
Editor — in der Vorschau gäbe es nichts zu tippen.

Die Kopfleiste ist flach gehalten und folgt dem Aufbau von Apostrophe:
links Neu, Öffnen (mit Zuletzt-Liste aus dem systemweiten Recent-Manager) und
Speichern, rechts Ansicht, Suche und Menü (`F10`).

Das **Drei-Punkte-Menü** ist ein echtes Widget-Popover wie bei Apostrophe, kein
Menümodell — nur so lassen sich Icons darstellen. Ganz oben steht eine Werkzeugzeile:
links der Zoom-Stepper (−  100 %  +, Klick auf die Prozentzahl setzt zurück),
rechts der Design-Umschalter (Zahnrad = System, Mond = Dunkel, Sonne = Hell).
Darunter der Schalter für die GPU-Beschleunigung, dann die Aktionen mit ihren
Kürzeln. Bewusst ohne Zwischenüberschriften — die Symbole erklären sich über
Tooltips. „System" folgt dem Theme, „Hell"/„Dunkel" erzwingen
die Variante über `gtk-application-prefer-dark-theme`. Bringt das System-Theme
die gewünschte Variante nicht mit (RavelOS-HUD-Phosphor existiert nur dunkel),
wird im Idle geprüft und auf `Mint-Y` / `Mint-Y-Dark` (bzw. `Adwaita` /
`Adwaita-dark`) ausgewichen.

### Theme folgt dem System — auch zur Laufzeit

Hell/Dunkel wird nicht am Theme-Namen geraten, sondern an der tatsächlich
aufgelösten Vordergrundfarbe gemessen (`theme::dark_for`, Luminanz). Grund: bei
eigenen Themes passen Theme-Name und Portal-Einstellung (`prefer-light`) oft nicht
zusammen. Wechselt das Theme oder `color-scheme`, werden Syntax-Schema und
Vorschaufarben sofort nachgezogen, ohne Neustart.

## Vorschau: WebKit (Standard) oder nativ

Standard ist die **HTML-Vorschau in WebKitGTK 6.0** – dieselbe Pipeline wie
Apostrophe: Markdown → HTML → WebKit mit GitHub-CSS. Der Unterschied liegt im
Update-Pfad:

| | Apostrophe | hier |
|---|---|---|
| Konverter | pandoc (Subprozess, Lua-Filter) | `pulldown-cmark` (in-process) |
| Update | `load_html()` bei jeder Änderung → Dokument neu laden (Flackern, Scrollsprung) | Hülle **einmal** laden, danach `to_blocks()` → JavaScript patcht nur die geänderten Blöcke (`replaceWith`) |
| Scrollstand | geht beim Neuladen verloren | bleibt erhalten |

Der Preis, gemessen mit derselben Datei:

| Situation | RSS gesamt |
|---|---|
| Start im Editor-Modus (Vorschau noch nicht gebaut) | **~148 MB** |
| Vorschau sichtbar (`renderer=web`) | **~400 MB** |
| Großes Dokument (1,8 MB) mit `renderer=native` | **1352 MB** → deshalb greift dort WebKit (~546 MB) |

Daraus folgen zwei Vorkehrungen:

- **Lazy:** Die WebView entsteht erst, wenn die Vorschau zum ersten Mal sichtbar
  wird. Wer nur editiert, zahlt die ~250 MB WebKit-Aufschlag nie.
- **Fallback in beide Richtungen:** Bei mehr als 100 000 Zeichen nimmt der Viewer
  WebKit auch dann, wenn `renderer=native` eingestellt ist — die native
  Darstellung setzt pro Zeile mehrere Text-Tags und wächst mit dem Dokument
  (1,8 MB ≈ 1,3 GB), WebKit bleibt konstant. In der Statusleiste steht dann
  „WebKit (großes Dokument)".

### GPU-Beschleunigung

Im Drei-Punkte-Menü unter **Darstellung** abschaltbar:

- **WebKit** übernimmt die Änderung sofort (`hardware-acceleration-policy`)
- **GTK** (der Renderer des Fensters) liest `GSK_RENDERER` beim Start — die
  Einstellung wirkt dort **nach einem Neustart** (das steht auch im Tooltip)
- `MARKDOWN_EASY_DEBUG=1 markdown-easy` zeigt, was gerade läuft:
  `[gpu] Display=:0 GSK-Renderer=GskGLRenderer Vorschau=WebKit`

## Markdown-Standard: was unterstützt wird

Parser: `pulldown-cmark` 0.13 (CommonMark 0.31.2). Aktivierte Erweiterungen und
ihr Stand in der Darstellung:

| Feature | Stand |
|---|---|
| CommonMark-Grundelemente | ✓ vollständig (Überschriften ATX/Setext, Listen, Zitate, Code, Betonung, Links) |
| Tabellen (GFM) | ✓ inkl. Spaltenausrichtung `:--` / `:-:` / `--:` |
| Durchstreichen | ✓ |
| Aufgabenlisten | ✓ Checkbox ersetzt das Aufzählungszeichen |
| Fußnoten | ✓ Referenz + Definition an der Stelle der Quelle |
| GFM-Alerts (`[!NOTE]`, `[!WARNING]` …) | ✓ mit Beschriftung |
| Mathe `$…$`, `$$…$$` | ✓ als Monospace (kein TeX-Rendering) |
| YAML-Frontmatter | ✓ erkannt und ausgeblendet |
| Autolinks `<https://…>` | ✓ |
| nackte URLs (GFM-Autolink) | ✗ kann `pulldown-cmark` 0.13 nicht (`ENABLE_GFM` = Alerts) |
| rohes HTML | ✗ wird verworfen |
| Bilder | ~ Alt-Text mit 🖼-Marker, keine Bildanzeige |
| Syntax-Highlighting der Codeblöcke | ✓ `syntect` (reines Rust, ~200 Sprachen), Theme `base16-eighties.dark` bzw. `InspiredGitHub`; Codeblöcke mit linker Farbkante und eigenem Hintergrund |
| Fußnoten am Dokumentende | ✓ GitHub/pandoc-Anordnung (Definitionen werden gesammelt) |
| Hoch-/Tiefstellung `^x^`, `~x~` | ✓ (pandoc-kompatibel, wie Apostrophe) |
| Mathe-Darstellung | ✗ nur als Text — kein MathJax/KaTeX |
| Smart Punctuation | ✗ bewusst aus — CommonMark/GFM ersetzen keine Anführungszeichen |

Darstellung (an GitHubs Markdown-CSS ausgerichtet): h1/h2 mit Trennlinie,
h1 2em … h6 .85em, Tabellen als Rahmen mit ausgerichteten Spalten, Codeblöcke
mit Hintergrund und engem Zeilenabstand, Zitate mit Balken und Einzug,
Listen mit hängendem Einzug (• ◦ ▪) und Folgesätzen auf Textebene.

## Typografie der Vorschau (an Apostrophe angelehnt)

Apostrophe rendert HTML mit GitHubs Markdown-CSS (`media/css/web/base.css`).
Diese Werte sind übernommen:

| | Apostrophe / GitHub | hier |
|---|---|---|
| Grundschrift | 16 px | 16 px (Zoom 50–320 %) |
| Zeilenhöhe | `line-height: 1.5` | `pixels_inside_wrap` 7 px |
| Satzbreite | `max-width: 980px; margin: auto` | 760 px Textspalte, zentriert |
| h1 … h6 | 2 / 1.5 / 1.25 / 1 / .875 / .85 em | identisch |
| Trennlinie unter h1/h2 | `border-bottom` | Linie aus `─`, Breite per Pango gemessen |
| Zitat | 4 px Rahmen links | Balken `▎` + Einzug, gedämpfte Farbe |
| Schriftgewicht | 600 (GitHub-CSS) | 600 für fett und Überschriften |
| Absatzabstand | `margin-bottom: .625em` | 10 px |
| Listen | Einzug 2em, hängend | 28 px pro Ebene, `indent -16`, Zeichen • ◦ ▪ |
| Zitat | 1em Rand + Balken | 20 px pro Ebene + `│`-Balken |
| Codeblock | `.85em`, `pre` mit 1em Innenabstand | `.85em`, 16 px Einzug, Hintergrund |
| Tabelle | echte Tabelle mit Zellrahmen | Rahmen aus Boxzeichen, Monospace, Spalten ausgerichtet |

Kosten: der Renderer rechnet Listenebenen, Tabellenspalten und Überschriftenlinien
mit — 4,9 ms bei 684 KB, 12,1 ms bei 1,8 MB (Benchmark: `bench_render`).

Zwei Fallstricke, die dabei Zeit gekostet haben und im Code kommentiert sind:
`scale` und `family` im **selben** `GtkTextTag` führen dazu, dass Pango die
Schriftfamilie verwirft (Tabellen wurden proportional und liefen aus dem Rahmen);
und `GtkTextTag`-Maße sind absolut, deshalb rechnet `Tags::set_column` alle
Einzüge bei jeder Größenänderung nach.

Was fehlt und warum: **echte Linien** (Trennlinie unter h1/h2, Zellrahmen,
Zitatbalken als Linie) kann `GtkTextTag` nicht zeichnen — das bräuchte
eingebettete Widgets (`GtkTextChildAnchor`), was die inkrementelle
Puffer-Patch-Logik verdoppelt. **Bilder** bleiben als `[Bild]` markiert.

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
view=viewer  # editor | split | viewer – Startansicht beim Öffnen einer Datei
theme=system # system | dark | light
zoom=5       # Index in die Zoom-Stufen, 5 = 100 %
width=1180
height=820
paned=620    # Trennposition im Modus "Beide"
```

Alles davon ist auch über Kopfleiste und Menü erreichbar; die Datei ist nur die
persistente Ablage. Ein `preview=0/1` aus früheren Versionen wird beim ersten
Start automatisch auf `view=editor` bzw. `view=split` migriert.

## Gemessen (Zielsystem: Ryzen AI 9 HX 370 / Radeon 890M, Mint 22.3, Release)

| Kennzahl | Wert |
|---|---|
| Vorschau-Render, 0,4 KB | 0,008 ms |
| Vorschau-Render, 684 KB | 4,9 ms (143 MB/s) |
| Vorschau-Render, 1,8 MB | 12,1 ms (152 MB/s) |
| Start bis Fenster sichtbar | 385 ms (3 Läufe: 374–398 ms) |
| RSS leeres Dokument | 155 MB |
| RSS 1,8-MB-Dokument | 167 MB |
| **Apostrophe**, gleiche 1,8-MB-Datei | **275 MB, 36 Threads** (vs. 167 MB, 23 Threads) |
| Vorschau-Renderer | `web` ≈ 415 MB, `native` ≈ 156 MB (siehe eigener Abschnitt) |

Das Parsen ist nicht der Flaschenhals: 4,5 ms pro Render bei 684 KB passen
locker in ein 16-ms-Frame, und ab 1,5 Mio. Zeichen schaltet die Vorschau ohnehin
ab. Die GTK4-Basis (GTK, GtkSourceView-Sprachdateien, Fonts, Mesa) dominiert den
Speicher; das Dokument kostet ~2–3× seiner Dateigröße.

Wer RAM spart: `GSK_RENDERER=cairo markdown-easy` (~25 MB weniger, Software-
Rasterung). Selbst messen: `grep VmRSS /proc/$(pgrep -x markdown-easy)/status`.
Benchmark wiederholen: `cargo test --release -- --ignored --nocapture bench_render`.

## Rendering: GPU oder Software?

`MARKDOWN_EASY_DEBUG=1 markdown-easy` schreibt beim Start eine Zeile wie:

```
[gpu] Display=:0 GSK-Renderer=GskGLRenderer Vorschau=WebKit
```

- **GSK-Renderer** ist das, was GTK selbst benutzt: `GskGLRenderer` (GPU über
  EGL/GLX), `GskCairoRenderer` (Software) oder `GskVulkanRenderer`.
  GTK wählt GL automatisch, wenn der Treiber es kann; erzwingbar mit
  `GSK_RENDERER=gl` bzw. `GSK_RENDERER=cairo`.
- **WebKit** zeichnet in einem eigenen Prozess. Es nutzt EGL/GL, wenn der
  Treiber es anbietet — auf diesem System mit Mesa/radeonsi also ja. WebGL und
  Medienwiedergabe sind bewusst **abgeschaltet** (kostet nur Speicher, wird für
  Markdown nicht gebraucht), ebenso der Seiten-Cache (`CacheModel::DocumentViewer`).
- Unter `Xvfb` (ohne GPU) steht dort zwangsläufig `GskCairoRenderer`, und WebKit
  meldet `libEGL warning: DRI3 error` — das ist der erwartete Software-Fall.

## Kompatibilität

| Bereich | Stand |
|---|---|
| Laufzeit-Anforderung | **GTK ≥ 4.12, GtkSourceView ≥ 5.2** (Feature-Pins `v4_12` / `v5_2`; keine 4.14-APIs im Code) |
| Getestet | Mint 22.3, GTK 4.14.5 / GSV 5.12, Cinnamon/X11, HiDPI 2× |
| Wayland | kein X11-Aufruf im Code, Backend wählt GDK (`GDK_BACKEND=wayland`) |
| Architektur | x86_64 verifiziert; Rust + GTK bauen auch auf arm64 |
| Andere OS | GTK4 existiert für Windows/macOS; der Renderer (`preview::render`) ist GTK-frei testbar, UI-Schicht nicht portiert |
| Paketierung | `.desktop` + MIME (`text/markdown`), Startmenü-Eintrag; kein Flatpak-Manifest |

Bewusst **nicht** optimiert (Kosten/Nutzen):

- **Inkrementelles Parsen** je Block: bei 1,8 MB spart es ~8 ms pro Tastendruck —
  unter der 16-ms-Grenze und oberhalb 1,5 Mio. Zeichen ist die Vorschau aus.
- **Streaming-Speichern**: beim Speichern entsteht eine transiente Kopie des Texts
  (kein Dauerzustand); atomar per `tmp`+`fsync`+`rename` ist wichtiger.
- **Sprachmanager beschneiden**: GtkSourceView scannt beim Start alle
  Sprachdefinitionen — das kostet Startzeit und RSS, abschaltbar nur ohne
  Syntax-Highlighting.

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
| `F9` | Ansicht durchschalten (Editor → Beide → Ansicht) |
| `Ctrl+1` / `Ctrl+2` / `Ctrl+3` | Ansicht direkt: Editor / Beide / Ansicht |
| `Ctrl+T` | Design durchschalten: System → Dunkel → Hell |
| `Ctrl+F` / `Ctrl+H` | Suchen / Ersetzen (Trefferzahl, vor/zurück) |
| `Ctrl+G` / `Ctrl+Shift+G` | Nächster / vorheriger Treffer |
| `Esc` | Suche schließen |
| `F10` | Drei-Punkte-Menü öffnen |
| `F11` | Vollbild |
| `Ctrl+Q` | Beenden (mit Rückfrage bei Änderungen) |

Diagnose: `MARKDOWN_EASY_DEBUG=1 markdown-easy datei.md` schreibt Theme- und
Schema-Erkennung nach stderr.

## Bewusste Grenzen (v0.1)

- Bilder: mit `renderer=web` sichtbar, nativ nur Alt-Text mit 🖼-Marker.
- Nackte URLs werden nicht automatisch verlinkt (Parser-Limit).
- Rohes HTML wird verworfen statt gerendert.
- Fußnoten stehen an der Stelle der Quelle, nicht gesammelt am Dokumentende.
- Kein Regex, keine Groß-/Kleinschreibung-Umschaltung, kein „Alle ersetzen".
- Scroll-Gleichlauf ist anteilig (Faktor), nicht zeilengenau.
- Änderungen durch fremde Programme werden nicht erkannt.
- Nur lokale Pfade (kein `gvfs`-URI ohne FUSE-Mount).

## Roadmap (nach Nutzen/Aufwand)

1. „Alle ersetzen", Regex und Groß-/Kleinschreibung in der Suchleiste.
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
src/htmlpreview.rs HTML-Vorschau: Blöcke, WebKit-Hülle, CSS, JS-Patch
src/viewer.rs    Umschalter web/nativ
src/preview.rs   native Darstellung: Markdown → Zeilen/Runs → Puffer-Patch
src/zoom.rs      Zoom-Stufen, CSS-Provider je View
src/settings.rs  config.ini in $XDG_CONFIG_HOME/markdown-easy
src/theme.rs     App-CSS, Theme-Erkennung hell/dunkel, Live-Wechsel
install.sh       Build + Installation nach ~/.local
dev/Dockerfile   Build-Verifikation ohne Host-Dev-Pakete
dev/org.ravel.MarkdownEasy.desktop
```
