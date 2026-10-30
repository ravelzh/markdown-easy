//! Native Markdown-Vorschau.
//!
//! Kein WebView, kein HTML: `pulldown-cmark` liefert Events, die hier zu
//! `Line`-Strukturen (Text + Inline-Runs + Blockstil) werden. Der GtkTextBuffer
//! wird zeilenweise gepatcht: gemeinsames Präfix und Suffix bleiben stehen,
//! nur der geänderte Mittelteil wird ersetzt. Das ist O(Änderung) statt
//! O(Dokument) und eliminiert das Flackern, das Reload-basierte Vorschauen
//! (WebKit) erzeugen.

use std::cell::RefCell;

use gtk::pango;
use gtk::prelude::*;
use pulldown_cmark::{Event, HeadingLevel, Options, Parser, Tag, TagEnd};

use crate::theme;

/// Ab dieser Größe wird die Live-Vorschau abgeschaltet (Parsing wäre teurer als der Nutzen).
pub const PREVIEW_LIMIT_CHARS: usize = 1_500_000;

/// Maximale Textbreite der Vorschau in Pixeln (≈ 47 Zeichen bei 16 px).
const CONTENT_WIDTH: i32 = 760;

const BOLD: u8 = 1;
const ITALIC: u8 = 2;
const STRIKE: u8 = 4;
const CODE: u8 = 8;
const LINK: u8 = 16;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Block {
    Para,
    H1,
    H2,
    H3,
    H4,
    H5,
    H6,
    Quote,
    Code,
    Item,
    Rule,
    TableHead,
    TableRow,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Run {
    pub start: usize,
    pub end: usize,
    pub flags: u8,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Line {
    /// Zeichenoffset des Zeilenanfangs im Gesamtdokument.
    pub start: usize,
    pub text: String,
    pub block: Block,
    pub runs: Vec<Run>,
    /// Listen- bzw. Zitat-Ebene (für Einzüge).
    pub level: u8,
}

struct Cell {
    text: String,
    runs: Vec<Run>,
}

// ---------------------------------------------------------------- Rendering

struct ListCtx {
    ordered: bool,
    next: u64,
}

struct Renderer {
    lines: Vec<Line>,
    cur: String,
    cur_len: usize,
    runs: Vec<Run>,
    block: Block,
    marker: Option<String>,
    total: usize,
    quote: usize,
    lists: Vec<ListCtx>,
    bold: u32,
    italic: u32,
    strike: u32,
    link: u32,
    head_row: bool,
    list_level: usize,
    cur_level: u8,
    in_table: bool,
    table_rows: Vec<(bool, Vec<Cell>)>,
    row: Vec<Cell>,
    cell_text: String,
    cell_runs: Vec<Run>,
    cell_len: usize,
}

impl Renderer {
    fn new() -> Self {
        Renderer {
            lines: Vec::new(),
            cur: String::new(),
            cur_len: 0,
            runs: Vec::new(),
            block: Block::Para,
            marker: None,
            total: 0,
            quote: 0,
            lists: Vec::new(),
            bold: 0,
            italic: 0,
            strike: 0,
            link: 0,
            head_row: false,
            list_level: 0,
            cur_level: 0,
            in_table: false,
            table_rows: Vec::new(),
            row: Vec::new(),
            cell_text: String::new(),
            cell_runs: Vec::new(),
            cell_len: 0,
        }
    }

    fn flags(&self) -> u8 {
        let mut flags = 0;
        if self.bold > 0 || self.head_row {
            flags |= BOLD;
        }
        if self.italic > 0 {
            flags |= ITALIC;
        }
        if self.strike > 0 {
            flags |= STRIKE;
        }
        if self.link > 0 {
            flags |= LINK;
        }
        flags
    }

    fn text(&mut self, text: &str, extra: u8) {
        let flags = self.flags() | extra;
        if self.in_table {
            for ch in text.chars() {
                if ch == '\n' {
                    continue;
                }
                self.cell_text.push(ch);
                let start = self.cell_len;
                self.cell_len += 1;
                if flags != 0 {
                    match self.cell_runs.last_mut() {
                        Some(last) if last.flags == flags && last.end == start => {
                            last.end = start + 1;
                        }
                        _ => self.cell_runs.push(Run {
                            start,
                            end: start + 1,
                            flags,
                        }),
                    }
                }
            }
            return;
        }
        for ch in text.chars() {
            if ch == '\n' {
                self.end_line();
                continue;
            }
            self.cur.push(ch);
            let start = self.cur_len;
            self.cur_len += 1;
            if flags != 0 {
                match self.runs.last_mut() {
                    Some(last) if last.flags == flags && last.end == start => last.end = start + 1,
                    _ => self.runs.push(Run {
                        start,
                        end: start + 1,
                        flags,
                    }),
                }
            }
        }
    }

    fn end_line(&mut self) {
        let empty = self.cur.is_empty() && self.marker.is_none() && self.quote == 0;
        if empty && self.block != Block::Code {
            return;
        }

        let mut text = String::new();
        if self.quote > 0 {
            // Feiner Balken als Ersatz für den Rahmen, den CSS setzen könnte.
            text.push_str("│ ");
        }
        if let Some(marker) = self.marker.take() {
            text.push_str(&marker);
        }

        let pad = text.chars().count();
        let mut runs = std::mem::take(&mut self.runs);
        if pad > 0 {
            for run in runs.iter_mut() {
                run.start += pad;
                run.end += pad;
            }
        }
        text.push_str(&self.cur);

        self.push_line(text, self.block, runs, self.cur_level);
    }

    fn push_line(&mut self, text: String, block: Block, runs: Vec<Run>, level: u8) {
        let start = self.total;
        self.total = start + text.chars().count() + 1;
        self.lines.push(Line {
            start,
            text,
            block,
            runs,
            level,
        });
        self.cur.clear();
        self.cur_len = 0;
    }

    /// Tabellenzeilen mit ausgerichteten Spalten ausgeben (Monospace ⇒ Zeichenbreite).
    fn emit_table(&mut self, rows: Vec<(bool, Vec<Cell>)>) {
        if rows.is_empty() {
            return;
        }
        let columns = rows.iter().map(|(_, cells)| cells.len()).max().unwrap_or(0);
        let mut widths = vec![0usize; columns];
        for (_, cells) in &rows {
            for (index, cell) in cells.iter().enumerate() {
                widths[index] = widths[index].max(cell.text.chars().count());
            }
        }

        for (header, cells) in rows {
            let mut text = String::new();
            let mut runs = Vec::new();
            for (index, cell) in cells.iter().enumerate() {
                if index > 0 {
                    text.push_str(" │ ");
                }
                let offset = text.chars().count();
                for run in &cell.runs {
                    runs.push(Run {
                        start: run.start + offset,
                        end: run.end + offset,
                        flags: run.flags,
                    });
                }
                text.push_str(&cell.text);
                if index + 1 < cells.len() {
                    let pad = widths[index].saturating_sub(cell.text.chars().count());
                    for _ in 0..pad {
                        text.push(' ');
                    }
                }
            }
            let block = if header {
                Block::TableHead
            } else {
                Block::TableRow
            };
            self.push_line(text, block, runs, 0);
        }
    }

    fn start(&mut self, tag: Tag<'_>) {
        match tag {
            Tag::Paragraph => {
                if self.quote > 0 {
                    self.block = Block::Quote;
                    self.cur_level = (self.quote - 1).min(2) as u8;
                } else {
                    self.block = Block::Para;
                    self.cur_level = 0;
                }
            }
            Tag::Heading { level, .. } => {
                self.block = match level {
                    HeadingLevel::H1 => Block::H1,
                    HeadingLevel::H2 => Block::H2,
                    HeadingLevel::H3 => Block::H3,
                    HeadingLevel::H4 => Block::H4,
                    HeadingLevel::H5 => Block::H5,
                    HeadingLevel::H6 => Block::H6,
                };
            }
            Tag::BlockQuote(_) => self.quote += 1,
            Tag::CodeBlock(_) => {
                self.end_line();
                self.block = Block::Code;
                self.cur_level = 0;
            }
            Tag::List(start) => {
                self.lists.push(ListCtx {
                    ordered: start.is_some(),
                    next: start.unwrap_or(1),
                });
                self.list_level = self.lists.len();
            }
            Tag::Item => {
                self.end_line();
                self.block = Block::Item;
                self.cur_level = (self.list_level.saturating_sub(1)).min(3) as u8;
                if let Some(list) = self.lists.last_mut() {
                    self.marker = Some(if list.ordered {
                        let marker = format!("{}. ", list.next);
                        list.next += 1;
                        marker
                    } else {
                        match self.list_level {
                            0 | 1 => "•  ".to_string(),
                            2 => "◦  ".to_string(),
                            _ => "▪  ".to_string(),
                        }
                    });
                } else {
                    self.marker = Some("•  ".to_string());
                }
            }
            Tag::Emphasis => self.italic += 1,
            Tag::Strong => self.bold += 1,
            Tag::Strikethrough => self.strike += 1,
            Tag::Link { .. } => self.link += 1,
            Tag::Image { .. } => self.text("[Bild]", 0),
            Tag::Table(_) => {
                self.end_line();
                self.in_table = true;
                self.table_rows.clear();
            }
            Tag::TableHead => {
                self.head_row = true;
                self.row.clear();
            }
            Tag::TableRow => self.row.clear(),
            Tag::TableCell => {
                self.cell_text.clear();
                self.cell_runs.clear();
                self.cell_len = 0;
            }
            _ => {}
        }
    }

    fn end(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::Paragraph | TagEnd::Heading(_) | TagEnd::Item | TagEnd::CodeBlock => {
                self.end_line();
            }
            TagEnd::BlockQuote(_) => self.quote = self.quote.saturating_sub(1),
            TagEnd::List(_) => {
                self.lists.pop();
                self.list_level = self.lists.len();
            }
            TagEnd::Emphasis => self.italic = self.italic.saturating_sub(1),
            TagEnd::Strong => self.bold = self.bold.saturating_sub(1),
            TagEnd::Strikethrough => self.strike = self.strike.saturating_sub(1),
            TagEnd::Link => self.link = self.link.saturating_sub(1),
            TagEnd::TableCell => {
                self.row.push(Cell {
                    text: self.cell_text.clone(),
                    runs: self.cell_runs.clone(),
                });
            }
            TagEnd::TableHead => {
                self.table_rows.push((true, std::mem::take(&mut self.row)));
                self.head_row = false;
            }
            TagEnd::TableRow => {
                self.table_rows.push((false, std::mem::take(&mut self.row)));
            }
            TagEnd::Table => {
                self.in_table = false;
                let rows = std::mem::take(&mut self.table_rows);
                self.emit_table(rows);
            }
            _ => {}
        }
    }

    fn soft_break(&mut self) {
        if !self.cur.ends_with(' ') && !self.cur.is_empty() {
            self.text(" ", 0);
        }
    }

    fn finish(mut self) -> Vec<Line> {
        self.end_line();
        // Keine leeren Phantomzeilen am Ende: sie würden bei jedem Patch
        // unnötige Deltas erzeugen.
        while self
            .lines
            .last()
            .map(|line| line.text.is_empty())
            .unwrap_or(false)
        {
            self.lines.pop();
        }
        self.lines
    }
}

pub fn render(markdown: &str) -> Vec<Line> {
    let mut options = Options::empty();
    options.insert(Options::ENABLE_TABLES);
    options.insert(Options::ENABLE_STRIKETHROUGH);
    options.insert(Options::ENABLE_TASKLISTS);
    options.insert(Options::ENABLE_FOOTNOTES);
    options.insert(Options::ENABLE_SMART_PUNCTUATION);

    let mut renderer = Renderer::new();
    for event in Parser::new_ext(markdown, options) {
        match event {
            Event::Start(tag) => renderer.start(tag),
            Event::End(tag) => renderer.end(tag),
            Event::Text(text) => renderer.text(&text, 0),
            Event::Code(text) => renderer.text(&text, CODE),
            Event::SoftBreak => renderer.soft_break(),
            Event::HardBreak => renderer.end_line(),
            Event::Rule => {
                renderer.end_line();
                renderer.text("────────────────────────", 0);
                renderer.block = Block::Rule;
                renderer.end_line();
                renderer.block = Block::Para;
            }
            Event::TaskListMarker(done) => {
                renderer.text(if done { "☑ " } else { "☐ " }, 0);
            }
            _ => {}
        }
    }
    renderer.finish()
}

// -------------------------------------------------------------------- Tags

struct Tags {
    para: gtk::TextTag,
    h1: gtk::TextTag,
    h2: gtk::TextTag,
    h3: gtk::TextTag,
    h4: gtk::TextTag,
    h5: gtk::TextTag,
    h6: gtk::TextTag,
    quote: gtk::TextTag,
    code: gtk::TextTag,
    item: gtk::TextTag,
    rule: gtk::TextTag,
    table_head: gtk::TextTag,
    table_row: gtk::TextTag,
    li: [gtk::TextTag; 4],
    quote_level: [gtk::TextTag; 3],
    bold: gtk::TextTag,
    italic: gtk::TextTag,
    strike: gtk::TextTag,
    inline_code: gtk::TextTag,
    link: gtk::TextTag,
}

impl Tags {
    fn new(buffer: &gtk::TextBuffer, view: &gtk::TextView) -> Self {
        let fg = theme::foreground(view);
        let dim = theme::hex(&fg, Some(0x99));
        let faint = theme::hex(&fg, Some(0x40));
        let code_bg = theme::hex(&fg, Some(0x14));
        let link = if theme::dark_for(view) {
            "#78aeed"
        } else {
            "#1c71d8"
        };

        Tags {
            // Zeilenabstand 1.5 wie im GitHub-CSS: 7 px Zusatz bei 16 px Grundschrift.
            para: mk(buffer, "para", |tag| {
                tag.pixels_below_lines(10).pixels_inside_wrap(7)
            }),
            h1: heading(buffer, "h1", 2.00, 26, 12),
            h2: heading(buffer, "h2", 1.50, 22, 10),
            h3: heading(buffer, "h3", 1.25, 18, 8),
            h4: heading(buffer, "h4", 1.10, 16, 6),
            h5: heading(buffer, "h5", 1.00, 14, 6),
            h6: mk(buffer, "h6", |tag| {
                tag.scale(0.85)
                    .weight(700)
                    .pixels_above_lines(14)
                    .pixels_below_lines(6)
            }),
            quote: mk(buffer, "quote", |tag| {
                tag.foreground(dim.as_str())
                    .pixels_below_lines(8)
                    .pixels_inside_wrap(4)
            }),
            code: mk(buffer, "code", |tag| {
                tag.family("monospace")
                    .paragraph_background(code_bg.as_str())
                    .scale(0.85)
                    .left_margin(16)
                    .right_margin(16)
                    .pixels_above_lines(8)
                    .pixels_below_lines(8)
                    .pixels_inside_wrap(4)
            }),
            item: mk(buffer, "item", |tag| tag.pixels_below_lines(4)),
            rule: mk(buffer, "rule", |tag| {
                tag.foreground(faint.as_str())
                    .pixels_above_lines(16)
                    .pixels_below_lines(16)
            }),
            table_head: mk(buffer, "table-head", |tag| {
                tag.family("monospace")
                    .scale(0.85)
                    .weight(700)
                    .pixels_below_lines(2)
            }),
            table_row: mk(buffer, "table-row", |tag| {
                tag.family("monospace")
                    .scale(0.85)
                    .pixels_below_lines(2)
            }),
            li: [
                mk(buffer, "li-1", |tag| tag.left_margin(28).indent(-16)),
                mk(buffer, "li-2", |tag| tag.left_margin(56).indent(-16)),
                mk(buffer, "li-3", |tag| tag.left_margin(84).indent(-16)),
                mk(buffer, "li-4", |tag| tag.left_margin(112).indent(-16)),
            ],
            quote_level: [
                mk(buffer, "quote-1", |tag| tag.left_margin(20)),
                mk(buffer, "quote-2", |tag| tag.left_margin(40)),
                mk(buffer, "quote-3", |tag| tag.left_margin(60)),
            ],
            bold: mk(buffer, "bold", |tag| tag.weight(700)),
            italic: mk(buffer, "italic", |tag| tag.style(pango::Style::Italic)),
            strike: mk(buffer, "strike", |tag| tag.strikethrough(true)),
            inline_code: mk(buffer, "inline-code", |tag| {
                tag.family("monospace").background(code_bg.as_str())
            }),
            link: mk(buffer, "link", |tag| {
                tag.foreground(link).underline(pango::Underline::Single)
            }),
        }
    }

    /// Setzt die Lesespalte: Basis-Einzug plus blockabhängige Zusätze.
    /// TextTag-Maße sind absolut, deshalb müssen alle Tags mitwandern.
    fn set_column(&self, base: i32) {
        for tag in [
            &self.para,
            &self.h1,
            &self.h2,
            &self.h3,
            &self.h4,
            &self.h5,
            &self.h6,
            &self.item,
            &self.rule,
            &self.table_head,
            &self.table_row,
        ] {
            tag.set_left_margin(base);
            tag.set_right_margin(base);
        }
        self.code.set_left_margin(base + 16);
        self.code.set_right_margin(base + 16);
        for (index, tag) in self.li.iter().enumerate() {
            tag.set_left_margin(base + 28 * (index as i32 + 1));
        }
        for (index, tag) in self.quote_level.iter().enumerate() {
            tag.set_left_margin(base + 20 * (index as i32 + 1));
        }
    }

    fn block(&self, block: Block) -> &gtk::TextTag {
        match block {
            Block::Para => &self.para,
            Block::H1 => &self.h1,
            Block::H2 => &self.h2,
            Block::H3 => &self.h3,
            Block::H4 => &self.h4,
            Block::H5 => &self.h5,
            Block::H6 => &self.h6,
            Block::Quote => &self.quote,
            Block::Code => &self.code,
            Block::Item => &self.item,
            Block::Rule => &self.rule,
            Block::TableHead => &self.table_head,
            Block::TableRow => &self.table_row,
        }
    }
}

fn heading(
    buffer: &gtk::TextBuffer,
    name: &str,
    scale: f64,
    above: i32,
    below: i32,
) -> gtk::TextTag {
    mk(buffer, name, |tag| {
        tag.scale(scale)
            .weight(700)
            .pixels_above_lines(above)
            .pixels_below_lines(below)
    })
}

fn mk(
    buffer: &gtk::TextBuffer,
    name: &str,
    configure: impl FnOnce(gtk::builders::TextTagBuilder) -> gtk::builders::TextTagBuilder,
) -> gtk::TextTag {
    let tag = configure(gtk::TextTag::builder().name(name)).build();
    buffer.tag_table().add(&tag);
    tag
}

fn apply_tags(buffer: &gtk::TextBuffer, tags: &Tags, lines: &[Line]) {
    for line in lines {
        let line_start = line.start as i32;
        let line_len = line.text.chars().count() as i32;
        if line_len > 0 {
            let start = buffer.iter_at_offset(line_start);
            let end = buffer.iter_at_offset(line_start + line_len);
            buffer.apply_tag(tags.block(line.block), &start, &end);
            let level = match line.block {
                Block::Item => Some(&tags.li[(line.level as usize).min(3)]),
                Block::Quote => Some(&tags.quote_level[(line.level as usize).min(2)]),
                _ => None,
            };
            if let Some(level) = level {
                buffer.apply_tag(level, &start, &end);
            }
        }
        for run in &line.runs {
            let start_off = line_start + run.start as i32;
            let end_off = line_start + run.end as i32;
            if end_off <= start_off {
                continue;
            }
            let start = buffer.iter_at_offset(start_off);
            let end = buffer.iter_at_offset(end_off);
            if run.flags & BOLD != 0 {
                buffer.apply_tag(&tags.bold, &start, &end);
            }
            if run.flags & ITALIC != 0 {
                buffer.apply_tag(&tags.italic, &start, &end);
            }
            if run.flags & STRIKE != 0 {
                buffer.apply_tag(&tags.strike, &start, &end);
            }
            if run.flags & CODE != 0 {
                buffer.apply_tag(&tags.inline_code, &start, &end);
            }
            if run.flags & LINK != 0 {
                buffer.apply_tag(&tags.link, &start, &end);
            }
        }
    }
}

// ----------------------------------------------------------------- Preview

pub struct Preview {
    view: gtk::TextView,
    buffer: gtk::TextBuffer,
    tags: Tags,
    palette: gtk::CssProvider,
    column: std::cell::Cell<i32>,
    lines: RefCell<Vec<Line>>,
}

impl Preview {
    pub fn new() -> Self {
        let buffer = gtk::TextBuffer::new(None::<&gtk::TextTagTable>);
        buffer.set_enable_undo(false);

        let view = gtk::TextView::builder()
            .buffer(&buffer)
            .editable(false)
            .cursor_visible(false)
            .wrap_mode(gtk::WrapMode::Word)
            .left_margin(0)
            .right_margin(0)
            .top_margin(20)
            .bottom_margin(24)
            .build();
        view.add_css_class("preview-palette");

        let palette = gtk::CssProvider::new();
        if let Some(display) = gtk::gdk::Display::default() {
            gtk::style_context_add_provider_for_display(
                &display,
                &palette,
                gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
            );
        }

        let tags = Tags::new(&buffer, &view);
        Preview {
            view,
            buffer,
            tags,
            palette,
            column: std::cell::Cell::new(-1),
            lines: RefCell::new(Vec::new()),
        }
    }

    pub fn widget(&self) -> &gtk::TextView {
        &self.view
    }

    /// Textspalte auf Lesebreite begrenzen und zentrieren (wie Apostrophes
    /// `max-width: 980px; margin: auto`). Wird nach jedem Layout-Wechsel gerufen.
    pub fn fit_width(&self) {
        let available = self.view.width();
        if available <= 0 {
            return;
        }
        let base = ((available - CONTENT_WIDTH) / 2).max(16);
        if base != self.column.get() {
            self.column.set(base);
            self.tags.set_column(base);
        }
    }

    pub fn set_markdown(&self, markdown: &str) {
        self.patch(render(markdown));
    }

    /// Palette der Vorschau an das Syntax-Schema des Editors angleichen
    /// (Hinter-/Vordergrund) und die abgeleiteten Tag-Farben neu setzen.
    /// Damit gibt es keinen sichtbaren Bruch zwischen den beiden Spalten.
    pub fn set_palette(&self, background: Option<&str>, foreground: Option<&str>, dark: bool) {
        let mut css = String::new();
        if let Some(background) = background {
            css.push_str(&format!(
                "textview.preview-palette, textview.preview-palette text {{ background-color: {background}; }}\n"
            ));
        }
        if let Some(foreground) = foreground {
            css.push_str(&format!(
                "textview.preview-palette text {{ color: {foreground}; }}\n"
            ));
        }
        self.palette.load_from_string(&css);

        let base = foreground
            .and_then(|color| gtk::gdk::RGBA::parse(color).ok())
            .unwrap_or_else(|| theme::foreground(&self.view));
        let dim = theme::hex(&base, Some(0x99));
        let faint = theme::hex(&base, Some(0x40));
        let code_background = theme::hex(&base, Some(0x18));
        let link = if dark { "#78aeed" } else { "#1c71d8" };

        self.tags.quote.set_foreground(Some(dim.as_str()));
        self.tags.rule.set_foreground(Some(faint.as_str()));
        self.tags
            .code
            .set_paragraph_background(Some(code_background.as_str()));
        self.tags
            .inline_code
            .set_background(Some(code_background.as_str()));
        self.tags.link.set_foreground(Some(link));
    }

    /// Hinweistext (z. B. wenn die Vorschau für große Dateien abgeschaltet ist).
    pub fn set_notice(&self, text: &str) {
        self.patch(vec![Line {
            start: 0,
            text: text.to_string(),
            block: Block::Quote,
            runs: Vec::new(),
            level: 0,
        }]);
    }

    /// Minimaler Puffer-Patch: Präfix und Suffix bleiben, nur das Delta wird ersetzt.
    fn patch(&self, new: Vec<Line>) {
        let old = std::mem::take(&mut *self.lines.borrow_mut());
        let (old_len, new_len) = (old.len(), new.len());

        let mut prefix = 0;
        while prefix < old_len && prefix < new_len && old[prefix] == new[prefix] {
            prefix += 1;
        }
        let mut suffix = 0;
        while suffix < old_len - prefix
            && suffix < new_len - prefix
            && old[old_len - 1 - suffix] == new[new_len - 1 - suffix]
        {
            suffix += 1;
        }

        let end_of = |lines: &[Line]| -> usize {
            lines
                .last()
                .map(|line| line.start + line.text.chars().count())
                .unwrap_or(0)
        };
        let start = if prefix < new_len {
            new[prefix].start
        } else {
            end_of(&old)
        };
        let old_end = if suffix == 0 {
            end_of(&old)
        } else {
            old[old_len - suffix].start
        };

        let middle = &new[prefix..new_len - suffix];
        let mut insert_text = middle
            .iter()
            .map(|line| line.text.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        if suffix > 0 && !middle.is_empty() {
            insert_text.push('\n');
        }

        if start != old_end || !insert_text.is_empty() {
            let buffer = &self.buffer;
            buffer.begin_irreversible_action();
            let mut from = buffer.iter_at_offset(start as i32);
            let mut to = buffer.iter_at_offset(old_end as i32);
            buffer.delete(&mut from, &mut to);
            if !insert_text.is_empty() {
                let mut at = buffer.iter_at_offset(start as i32);
                buffer.insert(&mut at, &insert_text);
                apply_tags(buffer, &self.tags, middle);
            }
            buffer.end_irreversible_action();
        }

        *self.lines.borrow_mut() = new;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headings_and_paragraphs() {
        let lines = render("# Titel\n\nEin **fetter** Text.");
        assert_eq!(lines[0].block, Block::H1);
        assert_eq!(lines[0].text, "Titel");
        assert_eq!(lines[1].block, Block::Para);
        assert_eq!(lines[1].text, "Ein fetter Text.");
        assert!(lines[1].runs.iter().any(|run| run.flags & BOLD != 0));
    }

    #[test]
    fn code_block_keeps_offsets() {
        let lines = render("```\na\nb\n```\n");
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].start, 0);
        assert_eq!(lines[1].start, 2);
        assert!(lines.iter().all(|line| line.block == Block::Code));
    }

    #[test]
    fn lists_get_markers() {
        let lines = render("- eins\n- zwei\n");
        assert_eq!(lines[0].text, "•  eins");
        assert_eq!(lines[1].text, "•  zwei");
    }

    #[test]
    #[ignore = "Benchmark: cargo test --release -- --ignored --nocapture"]
    fn bench_render() {
        let files = [
            ("/tmp/mdtest/demo.md", 200),
            ("/tmp/mdtest/mid.md", 10),
            ("/tmp/mdtest/big.md", 5),
        ];
        for (path, runs) in files {
            let Ok(text) = std::fs::read_to_string(path) else {
                continue;
            };
            // Aufwärmen
            std::hint::black_box(render(&text).len());
            let start = std::time::Instant::now();
            for _ in 0..runs {
                std::hint::black_box(render(&text));
            }
            let per_run = start.elapsed() / runs;
            println!(
                "{:<22} {:>6.1} KB  {:>6.3} ms/Render  ({:.1} MB/s)",
                path.rsplit('/').next().unwrap_or(path),
                text.len() as f64 / 1024.0,
                per_run.as_secs_f64() * 1000.0,
                (text.len() as f64 / 1e6) / per_run.as_secs_f64()
            );
        }
    }

    #[test]
    fn soft_break_joins_with_space() {
        let lines = render("ein\nzwei\n");
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].text, "ein zwei");
    }
}
