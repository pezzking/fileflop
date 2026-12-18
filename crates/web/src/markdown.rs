//! Markdown, formatted: the text is read with pulldown-cmark into blocks of styled pieces of text, then drawn
//! with egui in the theme's colours. HTML written in the Markdown is shown as text, never used; links open in a
//! new tab, and only http, https and mailto addresses are links at all.

use crate::lang::t;
use crate::select;
use crate::syntax::{self, Lang};
use crate::theme::{display, font, mix, mono, Pal, BODY_WEIGHT};
use eframe::egui::{self, text::LayoutJob, Align2, Color32, CornerRadius, Pos2, Rect, Sense, Stroke, StrokeKind, TextFormat, Ui};
use pulldown_cmark::{Alignment, CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};

/// A piece of text with one look.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Run {
    pub text: String,
    pub strong: bool,
    pub em: bool,
    pub strike: bool,
    pub code: bool,
    /// Where it leads, when it is a link with an address that may be opened (`safe_link`).
    pub link: Option<String>,
    /// It is the words of a link whose address is not opened (a relative one, or javascript:…).
    pub dead_link: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Align {
    Left,
    Center,
    Right,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    /// A task: done or not; None for an ordinary item.
    pub task: Option<bool>,
    /// Where a task's box ("[ ]" or "[x]") is in the text, in bytes.
    pub task_at: Option<usize>,
    pub blocks: Vec<Block>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    Heading(u8, Vec<Run>),
    Paragraph(Vec<Run>),
    Code { lang: String, text: String },
    Quote(Vec<Block>),
    List { start: Option<u64>, items: Vec<Item> },
    Rule,
    Table { align: Vec<Align>, head: Vec<Vec<Run>>, rows: Vec<Vec<Vec<Run>>> },
    /// HTML written in the Markdown: shown as the text it is.
    Html(String),
    /// A paragraph that is only a picture: its words, its address as written, and where a click on it leads
    /// (the link around it, or the picture itself on the web).
    Image { alt: String, src: String, link: Option<String> },
}

/// The address of a link if it may be opened from the page: http, https or mailto, nothing else.
pub fn safe_link(url: &str) -> Option<String> {
    let u = url.trim();
    let lower = u.to_ascii_lowercase();
    let ok = (lower.starts_with("http://") || lower.starts_with("https://")) && u.len() > lower.find("//").unwrap_or(0) + 2 || lower.starts_with("mailto:") && u.len() > 7;
    (ok && !u.chars().any(|c| c.is_control() || c.is_whitespace())).then(|| u.to_string())
}

/// What is being read: a container of blocks (the whole text, a quote, an item of a list).
enum Holder {
    Top,
    Quote,
    /// A task: done or not, and where its box is (bytes).
    Item(Option<(bool, usize)>),
}

#[derive(Default)]
struct TableState {
    align: Vec<Align>,
    head: Vec<Vec<Run>>,
    rows: Vec<Vec<Vec<Run>>>,
    row: Vec<Vec<Run>>,
}

/// Reads Markdown into blocks.
pub fn parse(text: &str) -> Vec<Block> {
    parse_lines(text).0
}

/// Reads Markdown into blocks, and says on which line of the text (the first is 0) each block begins: the
/// editor keeps its text and the formatted view beside it at the same place with that.
pub fn parse_lines(text: &str) -> (Vec<Block>, Vec<usize>) {
    // Where each block of the whole text begins, in bytes; `open` is where the one being read began.
    let mut begins: Vec<usize> = Vec::new();
    let mut open: Option<usize> = None;
    let opts = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    let mut holders: Vec<(Holder, Vec<Block>)> = vec![(Holder::Top, Vec::new())];
    let mut lists: Vec<(Option<u64>, Vec<Item>)> = Vec::new();
    let mut runs: Vec<Run> = Vec::new();
    let (mut strong, mut em, mut strike) = (0, 0, 0);
    let mut links: Vec<Option<String>> = Vec::new();
    // A picture being read: its address and its words.
    let mut image: Option<(String, String)> = None;
    let mut code: Option<(String, String)> = None;
    let mut html: Option<String> = None;
    let mut table: Option<TableState> = None;
    let mut heading: Option<u8> = None;

    fn add(holders: &mut [(Holder, Vec<Block>)], b: Block) {
        if let Some(h) = holders.last_mut() {
            h.1.push(b);
        }
    }
    // The words read so far as a paragraph (also the words of a tight list's item, which have none).
    fn flush(holders: &mut [(Holder, Vec<Block>)], runs: &mut Vec<Run>) {
        if runs.iter().all(|r| r.text.trim().is_empty()) {
            runs.clear();
            return;
        }
        // (A picture among words: its words.)
        for r in runs.iter_mut() {
            if let Some((_, alt)) = picture_of(&r.text) {
                r.text = alt;
            }
        }
        add(holders, Block::Paragraph(std::mem::take(runs)));
    }
    let style = |text: String, strong: i32, em: i32, strike: i32, links: &[Option<String>], code: bool| -> Run {
        let link = links.last().cloned().flatten();
        let dead_link = !links.is_empty() && link.is_none();
        Run { text, strong: strong > 0, em: em > 0, strike: strike > 0, code, link, dead_link }
    };

    for (ev, range) in Parser::new_ext(text, opts).into_offset_iter() {
        let done = holders.first().map(|h| h.1.len()).unwrap_or(0);
        if begins.len() < done {
            begins.resize(done, open.unwrap_or(range.start));
            open = None;
        }
        if open.is_none() && holders.len() == 1 {
            open = Some(range.start);
        }
        if let Some((_, alt)) = image.as_mut() {
            match ev {
                Event::End(TagEnd::Image) => {
                    let (src, alt) = image.take().unwrap_or_default();
                    // (A picture inside a link leads where the link does; else to the picture, if it may be opened.)
                    let mut r = style(alt, strong, em, strike, &links, false);
                    if links.is_empty() {
                        r.link = safe_link(&src);
                    }
                    r.dead_link = r.link.is_none();
                    runs.push(Run { text: format!("\u{1}{src}\u{1}{}", r.text), ..r });
                }
                Event::Text(t) | Event::Code(t) | Event::InlineHtml(t) | Event::Html(t) => alt.push_str(&t),
                _ => {}
            }
            continue;
        }
        if let Some((_, body)) = code.as_mut() {
            match ev {
                Event::End(TagEnd::CodeBlock) => {
                    let (lang, body) = code.take().unwrap_or_default();
                    add(&mut holders, Block::Code { lang, text: body.trim_end_matches('\n').to_string() });
                }
                Event::Text(t) => body.push_str(&t),
                _ => {}
            }
            continue;
        }
        if let Some(body) = html.as_mut() {
            match ev {
                Event::End(TagEnd::HtmlBlock) => {
                    let body = html.take().unwrap_or_default();
                    add(&mut holders, Block::Html(body.trim_end_matches('\n').to_string()));
                }
                Event::Html(t) | Event::Text(t) => body.push_str(&t),
                _ => {}
            }
            continue;
        }
        match ev {
            Event::Start(tag) => match tag {
                Tag::Paragraph => flush(&mut holders, &mut runs),
                Tag::Heading { level, .. } => {
                    flush(&mut holders, &mut runs);
                    heading = Some(match level {
                        HeadingLevel::H1 => 1,
                        HeadingLevel::H2 => 2,
                        HeadingLevel::H3 => 3,
                        HeadingLevel::H4 => 4,
                        HeadingLevel::H5 => 5,
                        HeadingLevel::H6 => 6,
                    });
                }
                Tag::BlockQuote(_) => {
                    flush(&mut holders, &mut runs);
                    holders.push((Holder::Quote, Vec::new()));
                }
                Tag::CodeBlock(kind) => {
                    flush(&mut holders, &mut runs);
                    let lang = match kind {
                        CodeBlockKind::Fenced(l) => l.split_whitespace().next().unwrap_or_default().to_string(),
                        CodeBlockKind::Indented => String::new(),
                    };
                    code = Some((lang, String::new()));
                }
                Tag::HtmlBlock => {
                    flush(&mut holders, &mut runs);
                    html = Some(String::new());
                }
                Tag::List(start) => {
                    flush(&mut holders, &mut runs);
                    lists.push((start, Vec::new()));
                }
                Tag::Item => {
                    flush(&mut holders, &mut runs);
                    holders.push((Holder::Item(None), Vec::new()));
                }
                Tag::Table(align) => {
                    flush(&mut holders, &mut runs);
                    let align = align
                        .into_iter()
                        .map(|a| match a {
                            Alignment::Center => Align::Center,
                            Alignment::Right => Align::Right,
                            _ => Align::Left,
                        })
                        .collect();
                    table = Some(TableState { align, ..Default::default() });
                }
                Tag::TableHead | Tag::TableRow => {
                    if let Some(t) = table.as_mut() {
                        t.row.clear();
                    }
                }
                Tag::TableCell => runs.clear(),
                Tag::Emphasis => em += 1,
                Tag::Strong => strong += 1,
                Tag::Strikethrough => strike += 1,
                Tag::Link { dest_url, .. } => links.push(safe_link(&dest_url)),
                Tag::Image { dest_url, .. } => image = Some((dest_url.to_string(), String::new())),
                _ => {}
            },
            Event::End(end) => match end {
                TagEnd::Paragraph => {
                    // A paragraph that is only pictures: each one a block of its own.
                    let pictures: Vec<&Run> = runs.iter().filter(|r| !r.text.trim().is_empty()).collect();
                    if !pictures.is_empty() && pictures.iter().all(|r| r.text.starts_with('\u{1}')) {
                        let found: Vec<Block> = pictures.iter().filter_map(|r| picture_of(&r.text).map(|(src, alt)| Block::Image { alt, src, link: r.link.clone() })).collect();
                        runs.clear();
                        for b in found {
                            add(&mut holders, b);
                        }
                    } else {
                        flush(&mut holders, &mut runs);
                    }
                }
                TagEnd::Heading(_) => {
                    for r in runs.iter_mut() {
                        if let Some((_, alt)) = picture_of(&r.text) {
                            r.text = alt;
                        }
                    }
                    add(&mut holders, Block::Heading(heading.take().unwrap_or(1), std::mem::take(&mut runs)));
                }
                TagEnd::BlockQuote(_) => {
                    flush(&mut holders, &mut runs);
                    if holders.len() > 1 {
                        let (_, blocks) = holders.pop().unwrap_or((Holder::Quote, Vec::new()));
                        add(&mut holders, Block::Quote(blocks));
                    }
                }
                TagEnd::Item => {
                    flush(&mut holders, &mut runs);
                    if holders.len() > 1 {
                        let (h, blocks) = holders.pop().unwrap_or((Holder::Item(None), Vec::new()));
                        let task = if let Holder::Item(t) = h { t } else { None };
                        if let Some(l) = lists.last_mut() {
                            l.1.push(Item { task: task.map(|t| t.0), task_at: task.map(|t| t.1), blocks });
                        }
                    }
                }
                TagEnd::List(_) => {
                    flush(&mut holders, &mut runs);
                    if let Some((start, items)) = lists.pop() {
                        add(&mut holders, Block::List { start, items });
                    }
                }
                TagEnd::TableCell => {
                    for r in runs.iter_mut() {
                        if let Some((_, alt)) = picture_of(&r.text) {
                            r.text = alt;
                        }
                    }
                    if let Some(t) = table.as_mut() {
                        t.row.push(std::mem::take(&mut runs));
                    }
                }
                TagEnd::TableHead => {
                    if let Some(t) = table.as_mut() {
                        t.head = std::mem::take(&mut t.row);
                    }
                }
                TagEnd::TableRow => {
                    if let Some(t) = table.as_mut() {
                        let row = std::mem::take(&mut t.row);
                        t.rows.push(row);
                    }
                }
                TagEnd::Table => {
                    if let Some(t) = table.take() {
                        add(&mut holders, Block::Table { align: t.align, head: t.head, rows: t.rows });
                    }
                }
                TagEnd::Emphasis => em -= 1,
                TagEnd::Strong => strong -= 1,
                TagEnd::Strikethrough => strike -= 1,
                TagEnd::Link => {
                    links.pop();
                }
                _ => {}
            },
            Event::Text(t) => runs.push(style(t.to_string(), strong, em, strike, &links, false)),
            Event::Code(t) => runs.push(style(t.to_string(), strong, em, strike, &links, true)),
            // HTML inside a line: the text as written.
            Event::InlineHtml(t) | Event::Html(t) => runs.push(style(t.to_string(), strong, em, strike, &links, false)),
            Event::FootnoteReference(t) => runs.push(style(format!("[^{t}]"), strong, em, strike, &links, false)),
            Event::InlineMath(t) | Event::DisplayMath(t) => runs.push(style(t.to_string(), strong, em, strike, &links, true)),
            Event::SoftBreak => runs.push(style(" ".into(), strong, em, strike, &links, false)),
            Event::HardBreak => runs.push(style("\n".into(), strong, em, strike, &links, false)),
            Event::Rule => {
                flush(&mut holders, &mut runs);
                add(&mut holders, Block::Rule);
            }
            Event::TaskListMarker(done) => {
                if let Some((Holder::Item(t), _)) = holders.last_mut() {
                    *t = Some((done, range.start));
                }
            }
        }
    }
    flush(&mut holders, &mut runs);
    // (Whatever is left open at the end belongs to the text as a whole.)
    while holders.len() > 1 {
        let (_, blocks) = holders.pop().unwrap_or((Holder::Top, Vec::new()));
        holders[0].1.extend(blocks);
    }
    let blocks = holders.pop().map(|h| h.1).unwrap_or_default();
    begins.resize(blocks.len(), open.unwrap_or(text.len()));
    // Bytes to lines, in one walk (the blocks come in the order of the text).
    let mut lines = Vec::with_capacity(begins.len());
    let (mut at, mut line) = (0, 0);
    for b in begins {
        let b = b.min(text.len());
        if b >= at {
            line += text.as_bytes()[at..b].iter().filter(|c| **c == b'\n').count();
            at = b;
        }
        lines.push(line);
    }
    (blocks, lines)
}

/// A picture's address and words, from the marked text a picture is kept as while reading.
fn picture_of(text: &str) -> Option<(String, String)> {
    let rest = text.strip_prefix('\u{1}')?;
    let (src, alt) = rest.split_once('\u{1}')?;
    Some((src.to_string(), alt.to_string()))
}

// ───────────────────────── drawing ─────────────────────────

/// A picture the Markdown shows, as the page has it.
pub enum Pic {
    /// Asked for, not here yet.
    Waiting,
    Ready(egui::TextureHandle),
    /// Not shown: from elsewhere, or it couldn't be read.
    No,
}

/// What drawing needs from the page: the theme, and pictures by their address. With `ticked`, the boxes of
/// tasks can be clicked, and the place of the one clicked (`Item::task_at`) is put there.
pub struct Look<'a> {
    pub pal: Pal,
    pub pictures: &'a mut dyn FnMut(&str) -> Pic,
    pub ticked: Option<&'a mut Option<usize>>,
}

const BODY: f32 = 14.5;
const LINE: f32 = 22.0;

fn code_fill(pal: &Pal) -> Color32 {
    mix(pal.card, pal.text, if pal.dark { 0.07 } else { 0.045 })
}

/// The words of a block as a layout, and where each piece's characters are (for links).
fn runs_job(runs: &[Run], size: f32, heading: bool, color: Color32, pal: &Pal, width: f32) -> (LayoutJob, Vec<(usize, usize, Option<String>)>) {
    let mut job = LayoutJob::default();
    job.wrap.max_width = width;
    let mut spans = Vec::new();
    let mut at = 0;
    for r in runs {
        let mut f = TextFormat { font_id: if heading { display(size) } else { font(size) }, color, line_height: Some(if heading { size * 1.3 } else { LINE.max(size * 1.5) }), ..Default::default() };
        if r.code {
            f.font_id = mono(size * 0.9);
            f.background = code_fill(pal);
            f.color = mix(pal.text, pal.accent, 0.25);
        }
        if r.strong && !heading && !r.code {
            f.coords = egui::epaint::text::VariationCoords::new([(b"wght", 760.0)]);
        } else if !heading && !r.code {
            f.coords = egui::epaint::text::VariationCoords::new([(b"wght", BODY_WEIGHT)]);
        }
        f.italics = r.em;
        if r.strike {
            f.strikethrough = Stroke::new(1.2, f.color);
        }
        if r.link.is_some() {
            f.color = pal.accent;
            f.underline = Stroke::new(1.0, pal.accent.gamma_multiply(0.6));
        }
        let n = r.text.chars().count();
        job.append(&r.text, 0.0, f);
        spans.push((at, at + n, r.link.clone()));
        at += n;
    }
    (job, spans)
}

/// The pieces of text being drawn (plan 053): the selection across them, and the number of the next one. The
/// pieces are numbered in the order `bits` gives their words.
struct Draw {
    sheet: select::Sheet,
    next: usize,
}

impl Draw {
    fn next(&mut self) -> usize {
        self.next += 1;
        self.next - 1
    }
}

/// Follows a link clicked in the text.
fn follow(url: &str) {
    #[cfg(test)]
    FOLLOWED.with(|f| f.borrow_mut().push(url.to_string()));
    crate::net::open_tab(url);
}

#[cfg(test)]
thread_local! {
    static FOLLOWED: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// The links of a text drawn at `at` (`resp` the answer of its piece): a hand over them, their address on hover,
/// a click (not a drag, which selects) opens it.
fn links(ui: &mut Ui, galley: &egui::Galley, spans: &[(usize, usize, Option<String>)], at: Pos2, resp: egui::Response) {
    if !spans.iter().any(|s| s.2.is_some()) {
        return;
    }
    let mut over: Option<String> = None;
    if let Some(pos) = resp.hover_pos() {
        let local = pos - at;
        let c = galley.cursor_from_pos(local).index.0;
        // The character under the pointer: the one before or after the nearest edge.
        for idx in [c.saturating_sub(1), c] {
            let a = galley.pos_from_cursor(egui::text::CCursor::new(idx));
            let b = galley.pos_from_cursor(egui::text::CCursor::new(idx + 1));
            if (a.min.y - b.min.y).abs() < 1.0 && local.x >= a.min.x && local.x <= b.min.x && local.y >= a.min.y && local.y <= a.max.y {
                over = spans.iter().find(|s| idx >= s.0 && idx < s.1).and_then(|s| s.2.clone());
                break;
            }
        }
    }
    if let Some(url) = over {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        if resp.clicked() {
            follow(&url);
        }
        resp.on_hover_text(url);
    }
}

/// One block of words, wrapped to the width there is.
fn words(ui: &mut Ui, runs: &[Run], size: f32, heading: bool, color: Color32, pal: &Pal, d: &mut Draw) {
    let width = ui.available_width().max(40.0);
    let (job, spans) = runs_job(runs, size, heading, color, pal, width);
    let galley = ui.painter().layout_job(job);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, galley.size().y), Sense::hover());
    let k = d.next();
    if let Some(resp) = d.sheet.piece(ui, k, rect.min, galley.clone(), color) {
        links(ui, &galley, &spans, rect.min, resp);
    }
}

/// A task's box, ticked or not, in `r` (about 14 points square); `hot` while the pointer is on a box that
/// can be clicked.
pub fn check_box(p: &egui::Painter, r: Rect, done: bool, hot: bool, pal: &Pal) {
    if done {
        p.rect_filled(r, CornerRadius::same(4), if hot { mix(pal.accent, pal.text, 0.2) } else { pal.accent });
        let s = r.width() / 14.0;
        let at = |x: f32, y: f32| r.min + egui::vec2(x * s, y * s);
        p.line_segment([at(3.0, 7.2), at(6.0, 10.2)], Stroke::new(1.8, pal.on_accent));
        p.line_segment([at(6.0, 10.2), at(11.0, 4.0)], Stroke::new(1.8, pal.on_accent));
    } else {
        p.rect(r, CornerRadius::same(4), pal.card, Stroke::new(1.4, if hot { pal.accent } else { pal.subtle }), StrokeKind::Inside);
    }
}

/// Draws the blocks, one under another.
pub fn show(ui: &mut Ui, blocks: &[Block], look: &mut Look) {
    show_marked(ui, blocks, look, &mut Vec::new());
}

/// Draws the blocks, and says how far down the screen each one begins.
pub fn show_marked(ui: &mut Ui, blocks: &[Block], look: &mut Look, tops: &mut Vec<f32>) {
    ui.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);
    tops.clear();
    // The words can be selected across the blocks and copied as plain text (`bits`).
    let mut d = Draw { sheet: select::Sheet::begin(ui, ui.make_persistent_id("markdown-selection"), look.pal), next: 0 };
    for (n, b) in blocks.iter().enumerate() {
        if n > 0 {
            ui.add_space(match b {
                Block::Heading(1 | 2, _) => 22.0,
                Block::Heading(..) => 16.0,
                _ => 12.0,
            });
        }
        tops.push(ui.cursor().min.y);
        block(ui, b, look, n, 0, &mut d);
    }
    let last = d.next.checked_sub(1);
    d.sheet.end(ui, last, |a, b| {
        let bits = bits(blocks);
        select::copy_text(a, b, |k| bits.get(k).map(|x| select::Bit { sep: x.sep, lead: &x.lead, text: &x.text }))
    });
}

/// A piece of a Markdown text as it is copied (plan 053).
#[derive(Clone, Debug, PartialEq)]
pub struct MdBit {
    /// Between it and the piece before: a blank line between blocks, a line break between the items of a list
    /// and the rows of a table, a tab between cells.
    pub sep: &'static str,
    /// In front of it when it is taken from its start: "- ", "3. ", "- [x] " (indented when nested).
    pub lead: String,
    pub text: String,
}

/// The pieces of a Markdown text in the order they are drawn (`block` numbers them the same way).
pub fn bits(blocks: &[Block]) -> Vec<MdBit> {
    fn runs_text(runs: &[Run]) -> String {
        runs.iter().map(|r| r.text.as_str()).collect()
    }
    fn one(out: &mut Vec<MdBit>, sep: &'static str, lead: &mut Option<String>, text: String) {
        out.push(MdBit { sep, lead: lead.take().unwrap_or_default(), text });
    }
    // `sep`: what goes before the first piece of this block; `lead`: the item's mark, for its first piece.
    fn walk(out: &mut Vec<MdBit>, b: &Block, sep: &'static str, lead: &mut Option<String>, depth: usize) {
        match b {
            Block::Heading(_, runs) | Block::Paragraph(runs) => one(out, sep, lead, runs_text(runs)),
            Block::Code { text, .. } | Block::Html(text) => one(out, sep, lead, text.clone()),
            Block::Rule => {}
            Block::Image { alt, .. } => one(out, sep, lead, format!("[{}]", if alt.trim().is_empty() { t("Picture") } else { alt.as_str() })),
            Block::Quote(inner) => {
                for (k, b) in inner.iter().enumerate() {
                    walk(out, b, if k == 0 { sep } else { "\n\n" }, lead, depth);
                }
            }
            Block::List { start, items } => {
                for (k, item) in items.iter().enumerate() {
                    let mark = match (item.task, start) {
                        (Some(true), _) => "- [x] ".to_string(),
                        (Some(false), _) => "- [ ] ".to_string(),
                        (None, Some(first)) => format!("{}. ", first + k as u64),
                        (None, None) => "- ".to_string(),
                    };
                    let mut mark = Some(format!("{}{mark}", "  ".repeat(depth)));
                    for (j, b) in item.blocks.iter().enumerate() {
                        walk(out, b, if k == 0 && j == 0 { sep } else { "\n" }, &mut mark, depth + 1);
                    }
                }
            }
            Block::Table { head, rows, .. } => {
                let cols = head.len().max(rows.iter().map(|r| r.len()).max().unwrap_or(0));
                for (r, row) in std::iter::once(head).chain(rows.iter()).enumerate() {
                    for c in 0..cols {
                        let s = if c > 0 { "\t" } else if r == 0 { sep } else { "\n" };
                        one(out, s, lead, row.get(c).map(|x| runs_text(x)).unwrap_or_default());
                    }
                }
            }
        }
    }
    let mut out = Vec::new();
    for b in blocks {
        walk(&mut out, b, "\n\n", &mut None, 0);
    }
    out
}

fn block(ui: &mut Ui, b: &Block, look: &mut Look, n: usize, depth: usize, d: &mut Draw) {
    let pal = look.pal;
    match b {
        Block::Heading(level, runs) => {
            let (size, color) = match level {
                1 => (26.0, pal.text),
                2 => (21.0, pal.text),
                3 => (17.5, pal.text),
                4 => (15.5, pal.text),
                _ => (14.5, pal.subtle),
            };
            words(ui, runs, size, true, color, &pal, d);
            if *level <= 2 {
                ui.add_space(6.0);
                let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 1.0), Sense::hover());
                ui.painter().hline(r.x_range(), r.center().y, Stroke::new(1.0, pal.border));
            }
        }
        Block::Paragraph(runs) => words(ui, runs, BODY, false, pal.text, &pal, d),
        Block::Code { lang, text } => code_card(ui, Lang::of_fence(lang), text, &pal, ("code", n, depth), d),
        Block::Html(text) => code_card(ui, Lang::Plain, text, &pal, ("html", n, depth), d),
        Block::Rule => {
            let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 14.0), Sense::hover());
            ui.painter().hline(r.x_range(), r.center().y, Stroke::new(1.0, pal.border));
        }
        Block::Quote(blocks) => {
            let top = ui.cursor().min;
            let inner = ui
                .horizontal_top(|ui| {
                    ui.add_space(16.0);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);
                        let mut quiet = Look { pal: Pal { text: pal.subtle, ..pal }, pictures: &mut *look.pictures, ticked: look.ticked.as_deref_mut() };
                        for (k, b) in blocks.iter().enumerate() {
                            if k > 0 {
                                ui.add_space(10.0);
                            }
                            block(ui, b, &mut quiet, k, depth + 1, d);
                        }
                    });
                })
                .response
                .rect;
            let bar = Rect::from_min_max(Pos2::new(top.x + 2.0, inner.min.y + 2.0), Pos2::new(top.x + 5.0, inner.max.y - 2.0));
            ui.painter().rect_filled(bar, CornerRadius::same(2), mix(pal.border, pal.accent, 0.35));
        }
        Block::List { start, items } => {
            for (k, item) in items.iter().enumerate() {
                if k > 0 {
                    ui.add_space(4.0);
                }
                ui.horizontal_top(|ui| {
                    let gutter = if start.is_some() { 30.0 } else { 22.0 };
                    // (A task's box answers a click when the page asked for that.)
                    let clickable = item.task_at.is_some() && look.ticked.is_some();
                    let (g, resp) = ui.allocate_exact_size(egui::vec2(gutter, LINE), if clickable { Sense::click() } else { Sense::hover() });
                    let p = ui.painter();
                    let mid = Pos2::new(g.min.x + 8.0, g.center().y);
                    match (item.task, start) {
                        (Some(done), _) => {
                            let r = Rect::from_center_size(Pos2::new(g.min.x + 8.0, g.center().y), egui::vec2(14.0, 14.0));
                            check_box(p, r, done, clickable && resp.hovered(), &pal);
                            if clickable {
                                let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(if done { t("Untick") } else { t("Tick") });
                                if resp.clicked() {
                                    if let (Some(t), Some(at)) = (look.ticked.as_deref_mut(), item.task_at) {
                                        *t = Some(at);
                                    }
                                }
                            }
                        }
                        (None, Some(first)) => {
                            p.text(Pos2::new(g.max.x - 8.0, g.center().y), Align2::RIGHT_CENTER, format!("{}.", first + k as u64), font(BODY), pal.subtle);
                        }
                        (None, None) => {
                            match depth % 3 {
                                0 => p.circle_filled(mid, 2.8, pal.subtle),
                                1 => p.circle_stroke(mid, 2.6, Stroke::new(1.3, pal.subtle)),
                                _ => p.rect_filled(Rect::from_center_size(mid, egui::vec2(4.5, 4.5)), CornerRadius::ZERO, pal.subtle),
                            };
                        }
                    }
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);
                        let mut faded = Look { pal: if item.task == Some(true) { Pal { text: pal.subtle, ..pal } } else { pal }, pictures: &mut *look.pictures, ticked: look.ticked.as_deref_mut() };
                        for (j, b) in item.blocks.iter().enumerate() {
                            if j > 0 {
                                ui.add_space(6.0);
                            }
                            block(ui, b, &mut faded, j, depth + 1, d);
                        }
                    });
                });
            }
        }
        Block::Table { align, head, rows } => table(ui, align, head, rows, &pal, (n, depth), d),
        // (A picture is a piece too, its words in brackets, though only those of one that isn't shown are drawn.)
        Block::Image { alt, src, link } => match (look.pictures)(src) {
            Pic::Ready(tex) => {
                d.next();
                let [w, h] = tex.size();
                let scale = (ui.available_width() / w as f32).min(1.0);
                let size = egui::vec2(w as f32, h as f32) * scale;
                let (r, resp) = ui.allocate_exact_size(size, if link.is_some() { Sense::click() } else { Sense::hover() });
                ui.painter().image(tex.id(), r, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
                if let Some(url) = link {
                    if resp.clicked() {
                        crate::net::open_tab(url);
                    }
                    resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(url);
                } else if !alt.is_empty() {
                    resp.on_hover_text(alt);
                }
            }
            Pic::Waiting => {
                d.next();
                let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width().min(320.0), 120.0), Sense::hover());
                ui.painter().rect(r, CornerRadius::same(10), code_fill(&pal), Stroke::new(1.0, pal.border), StrokeKind::Inside);
                ui.painter().text(r.center(), Align2::CENTER_CENTER, if alt.is_empty() { t("Picture…") } else { alt.as_str() }, font(13.0), pal.faint);
            }
            Pic::No => {
                // The picture's words instead, as a link to it when it is on the web.
                let words_of = if alt.trim().is_empty() { t("Picture").to_string() } else { alt.clone() };
                let link = link.clone();
                let run = Run { text: format!("[{words_of}]"), em: link.is_none(), dead_link: link.is_none(), link, ..Default::default() };
                words(ui, &[run], BODY, false, pal.subtle, &pal, d);
            }
        },
    }
}

/// Code on a card: monospace, coloured by its language, scrolled sideways when it is wider than the card.
fn code_card(ui: &mut Ui, lang: Lang, text: &str, pal: &Pal, id: (&str, usize, usize), d: &mut Draw) {
    let card = egui::Frame::new().fill(code_fill(pal)).stroke(Stroke::new(1.0, pal.border)).corner_radius(CornerRadius::same(10)).inner_margin(egui::Margin::symmetric(14, 12)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        egui::ScrollArea::horizontal().id_salt(id).auto_shrink([false, true]).show(ui, |ui| {
            let job = syntax::job(lang, text, mono(13.0), pal);
            let galley = ui.painter().layout_job(job);
            let (r, _) = ui.allocate_exact_size(galley.size(), Sense::hover());
            let k = d.next();
            d.sheet.piece(ui, k, r.min, galley, pal.text);
        });
    });
    // A small button in the card's corner copies the code; it shows a tick for a moment when it did.
    let rect = card.response.rect;
    let spot = egui::Rect::from_min_size(egui::pos2(rect.max.x - 34.0, rect.min.y + 6.0), egui::vec2(28.0, 28.0));
    let key = egui::Id::unique(("code-copied", id));
    let resp = ui.interact(spot, egui::Id::unique(("code-copy", id)), Sense::click());
    let now = ui.input(|i| i.time);
    let done = ui.ctx().data(|d| d.get_temp::<f64>(key)).is_some_and(|at| now - at < 1.6);
    if resp.clicked() {
        ui.ctx().copy_text(text.to_string());
        ui.ctx().data_mut(|d| d.insert_temp(key, now));
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(1700));
    }
    let over = resp.hovered();
    ui.painter().rect(spot, CornerRadius::same(7), if over { pal.hover } else { code_fill(pal) }, Stroke::new(1.0, if over { pal.border } else { egui::Color32::TRANSPARENT }), egui::StrokeKind::Inside);
    let (icon, ink) = if done { (crate::icons::Icon::Check, pal.accent) } else { (crate::icons::Icon::Copy, if over { pal.text } else { pal.faint }) };
    crate::icons::draw(ui.painter(), spot.shrink(6.0), icon, ink);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(if done { t("Copied") } else { t("Copy this code") });
}

fn table(ui: &mut Ui, align: &[Align], head: &[Vec<Run>], rows: &[Vec<Vec<Run>>], pal: &Pal, id: (usize, usize), d: &mut Draw) {
    let cols = head.len().max(rows.iter().map(|r| r.len()).max().unwrap_or(0));
    if cols == 0 {
        return;
    }
    const PAD: f32 = 12.0;
    const MOST: f32 = 320.0;
    // Each cell laid out once, at most MOST wide; a column is as wide as its widest cell.
    let lay = |runs: &[Run], strong: bool| {
        let runs: Vec<Run> = runs.iter().map(|r| Run { strong: r.strong || strong, ..r.clone() }).collect();
        let (job, spans) = runs_job(&runs, 13.5, false, pal.text, pal, MOST);
        (ui.painter().layout_job(job), spans)
    };
    let head_cells: Vec<_> = (0..cols).map(|c| lay(head.get(c).map(|v| v.as_slice()).unwrap_or(&[]), true)).collect();
    let body: Vec<Vec<_>> = rows.iter().map(|r| (0..cols).map(|c| lay(r.get(c).map(|v| v.as_slice()).unwrap_or(&[]), false)).collect()).collect();
    let mut widths = vec![0f32; cols];
    for row in std::iter::once(&head_cells).chain(body.iter()) {
        for (c, (g, _)) in row.iter().enumerate() {
            widths[c] = widths[c].max(g.size().x);
        }
    }
    let total: f32 = widths.iter().map(|w| w + PAD * 2.0).sum();
    egui::ScrollArea::horizontal().id_salt(("table", id)).auto_shrink([false, true]).show(ui, |ui| {
        let width = total.max(ui.available_width().min(total));
        let mut y = ui.cursor().min.y;
        let x0 = ui.cursor().min.x;
        let start_y = y;
        let mut lines = Vec::new();
        for (r, row) in std::iter::once(&head_cells).chain(body.iter()).enumerate() {
            let h = row.iter().map(|(g, _)| g.size().y).fold(0.0, f32::max) + 16.0;
            let band = Rect::from_min_size(Pos2::new(x0, y), egui::vec2(width, h));
            if r == 0 {
                ui.painter().rect_filled(band, CornerRadius { nw: 8, ne: 8, sw: 0, se: 0 }, code_fill(pal));
            }
            let mut x = x0;
            for (c, (g, spans)) in row.iter().enumerate() {
                let cell_w = widths[c] + PAD * 2.0;
                let gx = match align.get(c).copied().unwrap_or(Align::Left) {
                    Align::Left => x + PAD,
                    Align::Center => x + (cell_w - g.size().x) / 2.0,
                    Align::Right => x + cell_w - PAD - g.size().x,
                };
                let at = Pos2::new(gx, y + 8.0);
                let k = d.next();
                if let Some(resp) = d.sheet.piece(ui, k, at, g.clone(), pal.text) {
                    links(ui, g, spans, at, resp);
                }
                x += cell_w;
            }
            y += h;
            lines.push(y);
        }
        let outline = Rect::from_min_max(Pos2::new(x0, start_y), Pos2::new(x0 + width, y));
        for (k, ly) in lines.iter().enumerate() {
            if k + 1 < lines.len() {
                ui.painter().hline(outline.x_range(), *ly, Stroke::new(1.0, pal.border));
            }
        }
        ui.painter().rect_stroke(outline, CornerRadius::same(8), Stroke::new(1.0, pal.border), StrokeKind::Inside);
        ui.allocate_rect(outline, Sense::hover());
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text_of(runs: &[Run]) -> String {
        runs.iter().map(|r| r.text.as_str()).collect()
    }

    /// The plain text of a selection from `a` to `b` (plan 053).
    fn copied(md: &str, a: select::Spot, b: select::Spot) -> String {
        let bits = bits(&parse(md));
        select::copy_text(a, b, |k| bits.get(k).map(|x| select::Bit { sep: x.sep, lead: &x.lead, text: &x.text }))
    }

    #[test]
    fn a_selection_across_blocks_is_copied_as_plain_text() {
        use select::{Spot, END};
        let md = "# Beds\n\nIntro with **bold** words.\n\n- one\n- two\n  - inner\n- [x] done\n\n| A | B |\n|---|---|\n| 1 | 2 |\n\n```\nfn x() {}\nlet y = 2;\n```\n\n3. third\n";
        // Pieces: the heading 0, the paragraph 1, the items 2 to 5, the cells 6 to 9, the code 10, the item 11.
        assert_eq!(bits(&parse(md)).len(), 12);
        // From "bold" in the paragraph, through the list and the table, into the code.
        assert_eq!(copied(md, Spot::new(1, 11), Spot::new(10, 8)), "bold words.\n\n- one\n- two\n  - inner\n- [x] done\n\nA\tB\n1\t2\n\nfn x() {");
        // Backwards gives the same.
        assert_eq!(copied(md, Spot::new(10, 8), Spot::new(1, 11)), "bold words.\n\n- one\n- two\n  - inner\n- [x] done\n\nA\tB\n1\t2\n\nfn x() {");
        // The code block whole, as it is; an ordered item with its number.
        assert_eq!(copied(md, Spot::new(10, 0), Spot::new(11, END)), "fn x() {}\nlet y = 2;\n\n3. third");
        // Inside one item: no mark in front.
        assert_eq!(copied(md, Spot::new(3, 1), Spot::new(3, END)), "wo");
        // Everything (Ctrl+A).
        assert!(copied(md, Spot::new(0, 0), Spot::new(11, END)).starts_with("Beds\n\nIntro with bold words."));
    }

    /// A frame of a Markdown text drawn at the top left, with these events.
    fn frame(ctx: &egui::Context, blocks: &[Block], events: Vec<egui::Event>) -> egui::FullOutput {
        let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(600.0, 400.0))), events, focused: true, ..Default::default() };
        let mut out = ctx.run_ui(raw, |ui| show(ui, blocks, &mut Look { pal: Pal::dark(), pictures: &mut |_: &str| Pic::No, ticked: None }));
        out.textures_delta.clear();
        out
    }

    fn copies(out: &egui::FullOutput) -> Vec<String> {
        out.platform_output.commands.iter().filter_map(|c| if let egui::OutputCommand::CopyText(t) = c { Some(t.clone()) } else { None }).collect()
    }

    #[test]
    fn a_click_on_a_link_follows_it_and_a_drag_over_it_selects() {
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let blocks = parse("Go to [the site](https://example.com/a) now.\n\nThe second paragraph.\n");
        frame(&ctx, &blocks, vec![]);
        // Where "site" is: laid out as it is drawn.
        let Block::Paragraph(runs) = &blocks[0] else { panic!() };
        let (job, _) = runs_job(runs, BODY, false, Color32::WHITE, &Pal::dark(), 600.0);
        let g = ctx.fonts_mut(|f| f.layout_job(job));
        // (The edge between "s" and "ite".)
        let site = g.pos_from_cursor(egui::text::CCursor::new(11)).center();
        let button = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        FOLLOWED.with(|f| f.borrow_mut().clear());
        // A click: followed, nothing selected.
        frame(&ctx, &blocks, vec![egui::Event::PointerMoved(site)]);
        frame(&ctx, &blocks, vec![button(site, true)]);
        frame(&ctx, &blocks, vec![button(site, false)]);
        frame(&ctx, &blocks, vec![]);
        assert_eq!(FOLLOWED.with(|f| f.borrow().clone()), vec!["https://example.com/a".to_string()]);
        assert!(copies(&frame(&ctx, &blocks, vec![egui::Event::Copy])).is_empty(), "a click selects nothing");
        // A drag from the link into the second paragraph: not followed, and both are selected.
        FOLLOWED.with(|f| f.borrow_mut().clear());
        let below = Pos2::new(60.0, g.size().y + 12.0 + 11.0);
        frame(&ctx, &blocks, vec![egui::Event::PointerMoved(site)]);
        frame(&ctx, &blocks, vec![button(site, true)]);
        for k in 1..=6 {
            frame(&ctx, &blocks, vec![egui::Event::PointerMoved(site + (below - site) * (k as f32 / 6.0))]);
        }
        frame(&ctx, &blocks, vec![button(below, false)]);
        frame(&ctx, &blocks, vec![]);
        assert!(FOLLOWED.with(|f| f.borrow().is_empty()), "a drag doesn't follow the link");
        let got = copies(&frame(&ctx, &blocks, vec![egui::Event::Copy]));
        assert_eq!(got.len(), 1, "{got:?}");
        assert!(got[0].starts_with("ite now.\n\nThe sec"), "{got:?}");
    }

    /// How long a frame of a 3,000-line Markdown text takes, with a selection over most of it (plan 053). By hand:
    /// `cargo test --release --offline -p fileflop-web --features picture -- --ignored --nocapture markdown_frame`
    #[test]
    #[ignore]
    fn markdown_frame_time() {
        let mut md = String::new();
        for i in 0..500 {
            md.push_str(&format!("## Part {i}\n\nSome words about part {i}, with a [link](https://example.com/{i}).\n\n- one\n- two\n\n| a | b |\n|---|---|\n| {i} | x |\n\n"));
        }
        let blocks = parse(&md);
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        frame(&ctx, &blocks, vec![]);
        let started = web_time::Instant::now();
        for _ in 0..20 {
            frame(&ctx, &blocks, vec![]);
        }
        eprintln!("{} lines, nothing selected: {:?} a frame", md.lines().count(), started.elapsed() / 20);
        let all = egui::Event::Key { key: egui::Key::A, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::COMMAND };
        frame(&ctx, &blocks, vec![egui::Event::PointerMoved(Pos2::new(50.0, 10.0))]);
        frame(&ctx, &blocks, vec![all]);
        let started = web_time::Instant::now();
        for _ in 0..20 {
            frame(&ctx, &blocks, vec![]);
        }
        eprintln!("everything selected: {:?} a frame", started.elapsed() / 20);
        let started = web_time::Instant::now();
        let got = copies(&frame(&ctx, &blocks, vec![egui::Event::Copy]));
        eprintln!("copied {} characters in {:?}", got.first().map(|t| t.len()).unwrap_or(0), started.elapsed());
    }

    #[test]
    fn a_double_click_takes_a_word_and_ctrl_a_everything() {
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let blocks = parse("Plant beans early.\n\n- water\n");
        frame(&ctx, &blocks, vec![]);
        let Block::Paragraph(runs) = &blocks[0] else { panic!() };
        let (job, _) = runs_job(runs, BODY, false, Color32::WHITE, &Pal::dark(), 600.0);
        let g = ctx.fonts_mut(|f| f.layout_job(job));
        let beans = g.pos_from_cursor(egui::text::CCursor::new(8)).center();
        let button = |pressed| egui::Event::PointerButton { pos: beans, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        frame(&ctx, &blocks, vec![egui::Event::PointerMoved(beans)]);
        for p in [true, false, true, false] {
            frame(&ctx, &blocks, vec![button(p)]);
        }
        assert_eq!(copies(&frame(&ctx, &blocks, vec![egui::Event::Copy])), vec!["beans".to_string()]);
        let all = egui::Event::Key { key: egui::Key::A, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::COMMAND };
        frame(&ctx, &blocks, vec![all]);
        assert_eq!(copies(&frame(&ctx, &blocks, vec![egui::Event::Copy])), vec!["Plant beans early.\n\n- water".to_string()]);
    }

    #[test]
    fn the_main_kinds_of_blocks_are_read() {
        let md = "# Title\n\nSome **bold**, *slanted*, ~~gone~~ and `code`.\n\n## Second\n\n> quoted\n\n---\n\n```rust\nfn main() {}\n```\n";
        let b = parse(md);
        assert_eq!(b[0], Block::Heading(1, vec![Run { text: "Title".into(), ..Default::default() }]));
        let Block::Paragraph(runs) = &b[1] else { panic!("{:?}", b[1]) };
        assert_eq!(text_of(runs), "Some bold, slanted, gone and code.");
        assert!(runs.iter().any(|r| r.text == "bold" && r.strong && !r.em));
        assert!(runs.iter().any(|r| r.text == "slanted" && r.em));
        assert!(runs.iter().any(|r| r.text == "gone" && r.strike));
        assert!(runs.iter().any(|r| r.text == "code" && r.code));
        assert!(matches!(&b[2], Block::Heading(2, _)));
        let Block::Quote(inner) = &b[3] else { panic!("{:?}", b[3]) };
        assert!(matches!(&inner[0], Block::Paragraph(r) if text_of(r) == "quoted"));
        assert_eq!(b[4], Block::Rule);
        assert_eq!(b[5], Block::Code { lang: "rust".into(), text: "fn main() {}".into() });
        assert_eq!(b.len(), 6);
    }

    #[test]
    fn lists_nest_count_and_tick() {
        let b = parse("- one\n- two\n  - inner\n\n3. third\n4. fourth\n\n- [x] done\n- [ ] to do\n");
        let Block::List { start: None, items } = &b[0] else { panic!("{:?}", b[0]) };
        assert_eq!(items.len(), 2);
        assert!(matches!(&items[0].blocks[0], Block::Paragraph(r) if text_of(r) == "one"));
        assert!(matches!(&items[1].blocks[1], Block::List { items, .. } if items.len() == 1));
        assert!(matches!(&b[1], Block::List { start: Some(3), items } if items.len() == 2));
        let Block::List { items, .. } = &b[2] else { panic!("{:?}", b[2]) };
        assert_eq!((items[0].task, items[1].task), (Some(true), Some(false)));
        // Where each box is: exactly its three characters.
        let text = "- one\n- two\n  - inner\n\n3. third\n4. fourth\n\n- [x] done\n- [ ] to do\n";
        let at: Vec<&str> = items.iter().map(|i| &text[i.task_at.unwrap()..i.task_at.unwrap() + 3]).collect();
        assert_eq!(at, ["[x]", "[ ]"]);
        let Block::List { items: first, .. } = &b[0] else { panic!() };
        assert_eq!(first[0].task_at, None, "an ordinary item has no box");
        // Nested, in a quote, and after other text: still the box's own place.
        let text = "Intro é\n\n> - [ ] quoted\n\n1. first\n   - [X] nested\n";
        let mut found = Vec::new();
        fn boxes(b: &[Block], found: &mut Vec<usize>) {
            for b in b {
                match b {
                    Block::Quote(inner) => boxes(inner, found),
                    Block::List { items, .. } => {
                        for i in items {
                            found.extend(i.task_at);
                            boxes(&i.blocks, found);
                        }
                    }
                    _ => {}
                }
            }
        }
        boxes(&parse(text), &mut found);
        assert_eq!(found.iter().map(|a| &text[*a..*a + 3]).collect::<Vec<_>>(), ["[ ]", "[X]"]);
        assert!(matches!(&items[0].blocks[0], Block::Paragraph(r) if text_of(r) == "done"));
    }

    #[test]
    fn tables_keep_their_columns_and_alignment() {
        let b = parse("| Name | Size | Kind |\n|:-----|-----:|:----:|\n| a.md | 3 KB | text |\n| b | 1 | x |\n");
        let Block::Table { align, head, rows } = &b[0] else { panic!("{:?}", b[0]) };
        assert_eq!(align, &vec![Align::Left, Align::Right, Align::Center]);
        assert_eq!(head.iter().map(|c| text_of(c)).collect::<Vec<_>>(), vec!["Name", "Size", "Kind"]);
        assert_eq!(rows.len(), 2);
        assert_eq!(text_of(&rows[0][1]), "3 KB");
    }

    #[test]
    fn html_is_text_and_only_safe_links_open() {
        let b = parse("<div onclick=\"x()\">hi</div>\n\nSay <b>hi</b> [web](https://example.com/a) [mail](mailto:alice@example.com) [bad](javascript:alert(1)) [data](data:text/html,x) [here](notes.md)\n");
        assert_eq!(b[0], Block::Html("<div onclick=\"x()\">hi</div>".into()));
        let Block::Paragraph(runs) = &b[1] else { panic!("{:?}", b[1]) };
        assert!(text_of(runs).starts_with("Say <b>hi</b> web"), "{}", text_of(runs));
        let link = |w: &str| runs.iter().find(|r| r.text == w).unwrap().clone();
        assert_eq!(link("web").link.as_deref(), Some("https://example.com/a"));
        assert_eq!(link("mail").link.as_deref(), Some("mailto:alice@example.com"));
        for dead in ["bad", "data", "here"] {
            assert!(link(dead).link.is_none() && link(dead).dead_link, "{dead}");
        }
    }

    #[test]
    fn link_addresses_are_checked_by_their_scheme() {
        for ok in ["https://example.com", "HTTP://EXAMPLE.COM/x", "  https://example.com/a?b=c  ", "mailto:alice@example.com"] {
            assert!(safe_link(ok).is_some(), "{ok}");
        }
        for bad in ["javascript:alert(1)", " JavaScript:alert(1)", "data:text/html,<b>x</b>", "//example.com", "file:///etc/passwd", "notes.md", "#top", "https://", "mailto:", "vbscript:x", "https://exa mple.com", "https://example.com/\u{0}"] {
            assert!(safe_link(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn pictures_alone_are_blocks_and_inline_ones_are_their_words() {
        let b = parse("![A cat](cat.png)\n\nText with ![icon](https://example.com/i.png) inside.\n");
        assert_eq!(b[0], Block::Image { alt: "A cat".into(), src: "cat.png".into(), link: None });
        let Block::Paragraph(runs) = &b[1] else { panic!("{:?}", b[1]) };
        assert_eq!(text_of(runs), "Text with icon inside.");
        assert_eq!(runs.iter().find(|r| r.text == "icon").unwrap().link.as_deref(), Some("https://example.com/i.png"));
        // A picture inside a link leads where the link does.
        let b = parse("[![Build](https://example.com/badge.svg)](https://example.com/builds)\n\n[![x](a.png)](javascript:alert(1))\n");
        assert_eq!(b[0], Block::Image { alt: "Build".into(), src: "https://example.com/badge.svg".into(), link: Some("https://example.com/builds".into()) });
        assert_eq!(b[1], Block::Image { alt: "x".into(), src: "a.png".into(), link: None });
    }
}
