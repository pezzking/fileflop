//! JSON (and `.jsonl`, `.geojson`), YAML, TOML and XML looked at as a tree (plan 056): nodes that fold, the
//! count of what each holds, values in the theme's colours for code, "Expand all" and "Collapse all", a filter
//! that keeps the paths that match, and a click that copies a node's path (`items[3].name`) or its value.
//! Everything read is untrusted: the parsers keep their own limits on depth, the tree is a flat list (no
//! recursion to draw or drop it), at most `MOST_DEPTH` deep and `MOST_NODES` long. A file that doesn't read
//! gives the parser's line and column instead.

use crate::lang::{t, tf, tn};
use crate::syntax::{ink, Tok};
use crate::theme::{font, mono, Pal};
use crate::widgets::{elided, find_field, soft_button};
use eframe::egui::{self, Align2, CornerRadius, Pos2, Rect, ScrollArea, Sense, Stroke, StrokeKind, Ui};
use serde::de::{Deserialize, Deserializer, MapAccess, SeqAccess, Visitor};

/// Levels of a tree shown, at most; deeper ones are left out (and said).
pub const MOST_DEPTH: usize = 200;
/// Nodes shown, at most.
pub const MOST_NODES: usize = 300_000;
const ROW_H: f32 = 26.0;

/// What a node is, for its colour and how its path is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Is {
    Object,
    Array,
    Str,
    Num,
    /// `true`, `false`, `null`.
    Word,
    /// An XML element, an attribute, text, a comment.
    Element,
    Attr,
    Text,
    Comment,
}

/// One node of the flat tree.
#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub depth: u16,
    /// The parent's index (the top ones: `u32::MAX`).
    pub parent: u32,
    /// After this node and all below it: the next node that isn't below it.
    pub end: u32,
    /// A key (`name`), an index (`3`), a tag (`entry`), an attribute (`id`).
    pub key: String,
    /// Whether the key is an index in an array.
    pub index: bool,
    pub is: Is,
    /// A value as it is shown (a scalar, or an element's only text).
    pub value: String,
    /// How many nodes are directly below it.
    pub kids: u32,
}

/// A tree read from a file.
#[derive(Debug, Default)]
pub struct Read {
    pub nodes: Vec<Node>,
    /// Parts were left out: deeper than `MOST_DEPTH`, or past `MOST_NODES`.
    pub cut: bool,
    pub xml: bool,
}

/// Why a file doesn't read: where, and the parser's words.
#[derive(Debug, Clone, PartialEq)]
pub struct Problem {
    pub line: usize,
    pub column: usize,
    pub words: String,
}

/// A value of JSON, YAML or TOML in the order it was written (serde_json's own sorts keys).
#[derive(Debug)]
enum V {
    Null,
    Bool(bool),
    Num(String),
    Str(String),
    Arr(Vec<V>),
    Obj(Vec<(String, V)>),
}

impl V {
    fn as_key(self) -> String {
        match self {
            V::Null => "null".into(),
            V::Bool(b) => b.to_string(),
            V::Num(n) | V::Str(n) => n,
            V::Arr(_) | V::Obj(_) => "…".into(),
        }
    }
}

impl<'de> Deserialize<'de> for V {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<V, D::Error> {
        struct Vis;
        impl<'de> Visitor<'de> for Vis {
            type Value = V;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("a value")
            }
            fn visit_bool<E>(self, b: bool) -> Result<V, E> {
                Ok(V::Bool(b))
            }
            fn visit_i64<E>(self, n: i64) -> Result<V, E> {
                Ok(V::Num(n.to_string()))
            }
            fn visit_u64<E>(self, n: u64) -> Result<V, E> {
                Ok(V::Num(n.to_string()))
            }
            fn visit_i128<E>(self, n: i128) -> Result<V, E> {
                Ok(V::Num(n.to_string()))
            }
            fn visit_u128<E>(self, n: u128) -> Result<V, E> {
                Ok(V::Num(n.to_string()))
            }
            fn visit_f64<E>(self, n: f64) -> Result<V, E> {
                Ok(V::Num(n.to_string()))
            }
            fn visit_str<E>(self, s: &str) -> Result<V, E> {
                Ok(V::Str(s.to_string()))
            }
            fn visit_string<E>(self, s: String) -> Result<V, E> {
                Ok(V::Str(s))
            }
            fn visit_bytes<E>(self, b: &[u8]) -> Result<V, E> {
                Ok(V::Str(String::from_utf8_lossy(b).into_owned()))
            }
            fn visit_none<E>(self) -> Result<V, E> {
                Ok(V::Null)
            }
            fn visit_unit<E>(self) -> Result<V, E> {
                Ok(V::Null)
            }
            fn visit_some<D: Deserializer<'de>>(self, d: D) -> Result<V, D::Error> {
                V::deserialize(d)
            }
            fn visit_newtype_struct<D: Deserializer<'de>>(self, d: D) -> Result<V, D::Error> {
                V::deserialize(d)
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<V, A::Error> {
                let mut out = Vec::new();
                while let Some(v) = seq.next_element::<V>()? {
                    if out.len() < MOST_NODES {
                        out.push(v);
                    }
                }
                Ok(V::Arr(out))
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<V, A::Error> {
                let mut out = Vec::new();
                while let Some(k) = map.next_key::<V>()? {
                    let v = map.next_value::<V>()?;
                    if out.len() < MOST_NODES {
                        out.push((k.as_key(), v));
                    }
                }
                // (TOML's dates come as a table of one secret key.)
                if out.len() == 1 && out[0].0 == "$__toml_private_datetime" {
                    if let Some((_, V::Str(s))) = out.pop() {
                        return Ok(V::Str(s));
                    }
                }
                Ok(V::Obj(out))
            }
            fn visit_enum<A: serde::de::EnumAccess<'de>>(self, data: A) -> Result<V, A::Error> {
                // (YAML's tagged values: `!tag value` as the value.)
                use serde::de::VariantAccess;
                let (tag, rest): (V, _) = data.variant()?;
                let inner: V = rest.newtype_variant()?;
                Ok(V::Obj(vec![(format!("!{}", tag.as_key()), inner)]))
            }
        }
        d.deserialize_any(Vis)
    }
}

/// Puts a value and everything below it in the flat list, depth first.
fn flatten(v: V, key: String, index: bool, depth: usize, parent: u32, out: &mut Read) {
    if out.nodes.len() >= MOST_NODES {
        out.cut = true;
        return;
    }
    if depth >= MOST_DEPTH {
        out.cut = true;
        return;
    }
    let me = out.nodes.len() as u32;
    let (is, value) = match &v {
        V::Null => (Is::Word, "null".to_string()),
        V::Bool(b) => (Is::Word, b.to_string()),
        V::Num(n) => (Is::Num, n.clone()),
        V::Str(s) => (Is::Str, s.clone()),
        V::Arr(_) => (Is::Array, String::new()),
        V::Obj(_) => (Is::Object, String::new()),
    };
    out.nodes.push(Node { depth: depth as u16, parent, end: me + 1, key, index, is, value, kids: 0 });
    let mut kids = 0u32;
    let mut add = |item: V, key: String, index: bool, out: &mut Read| {
        let before = out.nodes.len();
        flatten(item, key, index, depth + 1, me, out);
        if out.nodes.len() > before {
            kids += 1;
        }
    };
    match v {
        V::Arr(items) => {
            for (i, item) in items.into_iter().enumerate() {
                add(item, i.to_string(), true, out);
            }
        }
        V::Obj(fields) => {
            for (k, item) in fields {
                add(item, k, false, out);
            }
        }
        _ => {}
    }
    let end = out.nodes.len() as u32;
    let n = &mut out.nodes[me as usize];
    n.end = end;
    n.kids = kids;
}

/// The deepest nesting of brackets and braces outside strings (a guard before a parser that may go deep).
fn bracket_depth(text: &str) -> usize {
    let (mut depth, mut most) = (0usize, 0usize);
    let mut in_str: Option<char> = None;
    let mut escaped = false;
    for c in text.chars() {
        if let Some(q) = in_str {
            if escaped {
                escaped = false;
            } else if c == '\\' && q == '"' {
                escaped = true;
            } else if c == q || c == '\n' {
                in_str = None;
            }
            continue;
        }
        match c {
            '"' | '\'' => in_str = Some(c),
            '[' | '{' => {
                depth += 1;
                most = most.max(depth);
            }
            ']' | '}' => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    most
}

/// The line and column (from 1) of a byte offset.
fn line_col(text: &str, at: usize) -> (usize, usize) {
    let mut at = at.min(text.len());
    while at > 0 && !text.is_char_boundary(at) {
        at -= 1;
    }
    let before = &text[..at];
    let line = before.matches('\n').count() + 1;
    let column = before.rsplit('\n').next().map(|l| l.chars().count()).unwrap_or(0) + 1;
    (line, column)
}

fn first_line(words: &str) -> String {
    words.lines().find(|l| !l.trim().is_empty()).unwrap_or("").trim().to_string()
}

/// Reads a file of this ending into a tree. None: not a kind that is shown as a tree.
pub fn read(ext: &str, text: &str) -> Option<Result<Read, Problem>> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let too_deep = || Problem { line: 1, column: 1, words: tf("it is nested more than {n} levels deep", &[("n", &MOST_DEPTH)]) };
    let value = match ext {
        "json" | "geojson" => {
            let mut de = serde_json::Deserializer::from_str(text);
            V::deserialize(&mut de).and_then(|v| de.end().map(|_| v)).map_err(|e| Problem { line: e.line().max(1), column: e.column().max(1), words: json_words(&e) })
        }
        "jsonl" | "ndjson" => {
            let mut items = Vec::new();
            let mut fail = None;
            for (i, line) in text.lines().enumerate() {
                if line.trim().is_empty() {
                    continue;
                }
                match serde_json::from_str::<V>(line) {
                    Ok(v) => items.push(v),
                    Err(e) => {
                        fail = Some(Problem { line: i + 1, column: e.column().max(1), words: json_words(&e) });
                        break;
                    }
                }
            }
            match fail {
                Some(p) => Err(p),
                None => Ok(V::Arr(items)),
            }
        }
        "yaml" | "yml" => {
            if bracket_depth(text) > MOST_DEPTH {
                return Some(Err(too_deep()));
            }
            serde_yaml::from_str::<V>(text).map_err(|e| {
                let (line, column) = e.location().map(|l| (l.line(), l.column())).unwrap_or((1, 1));
                Problem { line: line.max(1), column: column.max(1), words: first_line(&e.to_string()).split(" at line ").next().unwrap_or("").to_string() }
            })
        }
        "toml" => {
            if bracket_depth(text) > MOST_DEPTH {
                return Some(Err(too_deep()));
            }
            toml::from_str::<V>(text).map_err(|e| {
                let (line, column) = e.span().map(|s| line_col(text, s.start)).unwrap_or((1, 1));
                Problem { line, column, words: first_line(e.message()) }
            })
        }
        "xml" => return Some(read_xml(text)),
        _ => return None,
    };
    Some(value.map(|v| {
        let mut out = Read::default();
        match v {
            // (The top object's or array's own row would say nothing: its members are the top rows.)
            V::Obj(fields) => {
                for (k, item) in fields {
                    flatten(item, k, false, 0, u32::MAX, &mut out);
                }
            }
            V::Arr(items) => {
                for (i, item) in items.into_iter().enumerate() {
                    flatten(item, i.to_string(), true, 0, u32::MAX, &mut out);
                }
            }
            other => flatten(other, String::new(), false, 0, u32::MAX, &mut out),
        }
        out
    }))
}

fn json_words(e: &serde_json::Error) -> String {
    e.to_string().split(" at line ").next().unwrap_or("").replace('`', "\"")
}

/// XML into the flat list, without recursion: elements with their attributes, text and comments below them;
/// an element holding only text shows it as its value.
fn read_xml(text: &str) -> Result<Read, Problem> {
    let opts = roxmltree::ParsingOptions { allow_dtd: true, nodes_limit: MOST_NODES as u32, ..Default::default() };
    let doc = roxmltree::Document::parse_with_options(text, opts).map_err(|e| {
        let p = e.pos();
        Problem { line: p.row as usize, column: p.col as usize, words: first_line(&e.to_string()).split(" at ").next().unwrap_or("").to_string() }
    })?;
    let mut out = Read { xml: true, ..Default::default() };
    // (node, depth, parent) to visit; the children are pushed in reverse so they come out in order.
    let mut todo: Vec<(roxmltree::Node, usize, u32)> = doc.root().children().rev().map(|n| (n, 0, u32::MAX)).collect();
    while let Some((n, depth, parent)) = todo.pop() {
        if out.nodes.len() >= MOST_NODES {
            out.cut = true;
            break;
        }
        if depth >= MOST_DEPTH {
            out.cut = true;
            continue;
        }
        let me = out.nodes.len() as u32;
        let node = |key: String, is: Is, value: String| Node { depth: depth as u16, parent, end: me + 1, key, index: false, is, value, kids: 0 };
        if n.is_element() {
            let texts: Vec<&str> = n.children().filter(|c| c.is_text()).filter_map(|c| c.text()).filter(|s| !s.trim().is_empty()).collect();
            let only_text = n.children().all(|c| c.is_text()) && texts.len() == 1;
            let value = if only_text { texts[0].trim().to_string() } else { String::new() };
            out.nodes.push(node(n.tag_name().name().to_string(), Is::Element, value));
            for a in n.attributes() {
                if out.nodes.len() >= MOST_NODES {
                    break;
                }
                let a_me = out.nodes.len() as u32;
                out.nodes.push(Node { depth: depth as u16 + 1, parent: me, end: a_me + 1, key: a.name().to_string(), index: false, is: Is::Attr, value: a.value().to_string(), kids: 0 });
            }
            if !only_text {
                for c in n.children().rev() {
                    if c.is_element() || c.is_comment() || (c.is_text() && c.text().is_some_and(|s| !s.trim().is_empty())) {
                        todo.push((c, depth + 1, me));
                    }
                }
            }
        } else if n.is_text() {
            out.nodes.push(node(String::new(), Is::Text, n.text().unwrap_or("").trim().to_string()));
        } else if n.is_comment() {
            out.nodes.push(node(String::new(), Is::Comment, n.text().unwrap_or("").trim().to_string()));
        }
        // (Processing instructions and the rest are left out.)
    }
    // Where each node's part ends, and how many each holds, from the parents (one pass from the back).
    let len = out.nodes.len();
    let mut ends: Vec<u32> = (0..len as u32).map(|i| i + 1).collect();
    let mut kids = vec![0u32; len];
    for i in (0..len).rev() {
        let p = out.nodes[i].parent;
        if p != u32::MAX {
            let p = p as usize;
            ends[p] = ends[p].max(ends[i]);
            kids[p] += 1;
        }
    }
    for (i, n) in out.nodes.iter_mut().enumerate() {
        n.end = ends[i];
        n.kids = kids[i];
    }
    Ok(out)
}

/// The path of a node as people write it: `items[3].name`, `["a key"].x`; in XML `/feed/entry[2]/@id`.
pub fn path_of(read: &Read, i: usize) -> String {
    let mut chain = Vec::new();
    let mut at = i as u32;
    while at != u32::MAX && (at as usize) < read.nodes.len() && chain.len() <= MOST_DEPTH {
        chain.push(at as usize);
        at = read.nodes[at as usize].parent;
    }
    chain.reverse();
    let mut out = String::new();
    for &c in &chain {
        let n = &read.nodes[c];
        if read.xml {
            match n.is {
                Is::Attr => out.push_str(&format!("/@{}", n.key)),
                Is::Text => out.push_str("/text()"),
                Is::Comment => out.push_str("/comment()"),
                _ => {
                    // (The place among the parent's children of the same name, from 1, when there is more than one.)
                    let same: Vec<usize> = siblings(read, c).into_iter().filter(|&s| read.nodes[s].is == Is::Element && read.nodes[s].key == n.key).collect();
                    if same.len() > 1 {
                        let k = same.iter().position(|&s| s == c).unwrap_or(0) + 1;
                        out.push_str(&format!("/{}[{k}]", n.key));
                    } else {
                        out.push_str(&format!("/{}", n.key));
                    }
                }
            }
        } else if n.index {
            out.push_str(&format!("[{}]", n.key));
        } else if !n.key.is_empty() && n.key.chars().all(|ch| ch.is_alphanumeric() || ch == '_' || ch == '$') && !n.key.starts_with(|ch: char| ch.is_ascii_digit()) {
            if !out.is_empty() {
                out.push('.');
            }
            out.push_str(&n.key);
        } else {
            out.push_str(&format!("[{}]", serde_json::to_string(&n.key).unwrap_or_default()));
        }
    }
    out
}

/// The nodes directly below the parent of `i` (the top ones for a top node).
fn siblings(read: &Read, i: usize) -> Vec<usize> {
    let parent = read.nodes[i].parent;
    let (from, to) = if parent == u32::MAX { (0, read.nodes.len()) } else { (parent as usize + 1, read.nodes[parent as usize].end as usize) };
    let mut out = Vec::new();
    let mut at = from;
    while at < to && at < read.nodes.len() {
        out.push(at);
        at = (read.nodes[at].end as usize).max(at + 1);
    }
    out
}

/// The tree on screen.
pub struct Tree {
    pub read: Read,
    open: Vec<bool>,
    pub filter: String,
    /// What the filter keeps (a node that matches and everything above it); None: no filter.
    kept: Option<Vec<bool>>,
    /// The nodes in view, in order.
    rows: Vec<u32>,
    rows_for: (String, u64),
    /// Changes of what is open, counted (so the rows are made again only then).
    turns: u64,
}

impl Tree {
    pub fn new(read: Read) -> Tree {
        // Open at first: the top two levels, or all of a small file.
        let small = read.nodes.len() <= 300;
        let open = read.nodes.iter().map(|n| small || n.depth < 1).collect();
        let mut tree = Tree { read, open, filter: String::new(), kept: None, rows: Vec::new(), rows_for: (String::from("\u{0}"), 0), turns: 0 };
        tree.refresh();
        tree
    }

    fn refresh(&mut self) {
        let needle = self.filter.trim().to_lowercase();
        self.kept = if needle.is_empty() {
            None
        } else {
            let mut kept = vec![false; self.read.nodes.len()];
            for (i, n) in self.read.nodes.iter().enumerate() {
                if n.key.to_lowercase().contains(&needle) || n.value.to_lowercase().contains(&needle) {
                    let mut at = i as u32;
                    while at != u32::MAX && !kept[at as usize] {
                        kept[at as usize] = true;
                        at = self.read.nodes[at as usize].parent;
                    }
                }
            }
            Some(kept)
        };
        let mut rows = Vec::new();
        let mut i = 0usize;
        while i < self.read.nodes.len() {
            let n = &self.read.nodes[i];
            if let Some(kept) = &self.kept {
                if !kept[i] {
                    i = (n.end as usize).max(i + 1);
                    continue;
                }
            }
            rows.push(i as u32);
            // (With a filter, what it keeps is shown open.)
            let open = self.kept.is_some() || self.open[i];
            i = if open { i + 1 } else { (n.end as usize).max(i + 1) };
        }
        self.rows = rows;
        self.rows_for = (self.filter.clone(), self.turns);
    }

    pub fn set_all(&mut self, open: bool) {
        for o in &mut self.open {
            *o = open;
        }
        self.turns += 1;
    }

    fn toggle(&mut self, i: usize) {
        if let Some(o) = self.open.get_mut(i) {
            *o = !*o;
        }
        self.turns += 1;
    }
}

/// What a click on the tree asks for.
pub enum Did {
    Copied(String),
}

/// Draws the tree in `area`. Gives back a path or value clicked (to be copied).
pub fn show(ui: &mut Ui, area: Rect, tree: &mut Tree, pal: &Pal) -> Option<Did> {
    if tree.rows_for != (tree.filter.clone(), tree.turns) {
        tree.refresh();
    }
    ui.painter().rect(area, CornerRadius::same(14), pal.card, Stroke::new(1.0, pal.border), StrokeKind::Inside);
    let inner = area.shrink2(egui::vec2(14.0, 12.0));
    let top = Rect::from_min_size(inner.min, egui::vec2(inner.width(), 34.0));
    let mut line = ui.new_child(egui::UiBuilder::new().max_rect(top).layout(egui::Layout::left_to_right(egui::Align::Center)));
    let narrow = inner.width() < 520.0;
    let field_w = if narrow { (inner.width() - 200.0).max(80.0) } else { 260.0 };
    find_field(&mut line, &mut tree.filter, t("Filter"), field_w);
    let filtering = tree.kept.is_some();
    line.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        if !filtering {
            if soft_button(ui, t("Collapse all"), None, pal, false).clicked() {
                tree.set_all(false);
            }
            if soft_button(ui, t("Expand all"), None, pal, false).clicked() {
                tree.set_all(true);
            }
        }
        // (The count only where it can't crowd the filter: the buttons' words are long in German.)
        if inner.width() >= 720.0 {
            let count = tn(tree.read.nodes.len(), "1 item", "{n} items");
            ui.label(egui::RichText::new(count).font(font(12.5)).color(pal.subtle));
        }
    });
    let mut body = Rect::from_min_max(Pos2::new(inner.min.x, top.max.y + 8.0), inner.max);
    if tree.read.cut {
        let words = tf("Parts deeper than {depth} levels, or past {n} items, are left out.", &[("depth", &MOST_DEPTH), ("n", &MOST_NODES)]);
        let g = elided(ui.painter(), &words, font(12.0), pal.faint, body.width());
        ui.painter().galley(Pos2::new(body.min.x, body.max.y - g.size().y), g, pal.faint);
        body.max.y -= 22.0;
    }
    let mut did = None;
    let mut toggle = None;
    let key_font = mono(13.0);
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(body));
    let rows = tree.rows.clone();
    ScrollArea::vertical().id_salt("data-tree").auto_shrink([false, false]).show_rows(&mut child, ROW_H, rows.len(), |ui, range| {
        ui.spacing_mut().item_spacing.y = 0.0;
        for &i in &rows[range] {
            let i = i as usize;
            let n = &tree.read.nodes[i];
            let width = ui.available_width().max(200.0);
            let (row, row_resp) = ui.allocate_exact_size(egui::vec2(width, ROW_H), Sense::click());
            let p = ui.painter();
            if row_resp.hovered() {
                p.rect_filled(row, CornerRadius::same(6), pal.hover);
            }
            let x0 = row.min.x + 6.0 + n.depth as f32 * 18.0;
            let cy = row.center().y;
            let holds = n.kids > 0;
            let open = tree.kept.is_some() || tree.open[i];
            if holds {
                // A drawn triangle: right when folded, down when open.
                let c = Pos2::new(x0 + 6.0, cy);
                let pts = if open { vec![Pos2::new(c.x - 4.0, c.y - 2.5), Pos2::new(c.x + 4.0, c.y - 2.5), Pos2::new(c.x, c.y + 3.0)] } else { vec![Pos2::new(c.x - 2.5, c.y - 4.0), Pos2::new(c.x - 2.5, c.y + 4.0), Pos2::new(c.x + 3.0, c.y)] };
                p.add(egui::Shape::convex_polygon(pts, pal.subtle, Stroke::NONE));
            }
            let mut x = x0 + 18.0;
            // The key: a name, an index, a tag or an attribute.
            let (key_text, key_tok) = match n.is {
                Is::Element => (format!("<{}>", n.key), Tok::Name),
                Is::Attr => (format!("@{}", n.key), Tok::Attr),
                Is::Text | Is::Comment => (String::new(), Tok::Plain),
                _ if n.index => (n.key.clone(), Tok::Punct),
                _ => (n.key.clone(), Tok::Name),
            };
            let mut key_rect = None;
            if !key_text.is_empty() {
                let g = elided(p, &key_text, key_font.clone(), ink(key_tok, pal), (row.max.x - x - 60.0).max(40.0).min(420.0));
                let r = Rect::from_min_size(Pos2::new(x, cy - g.size().y / 2.0), g.size());
                p.galley(r.min, g, ink(key_tok, pal));
                key_rect = Some(r);
                x = r.max.x + 10.0;
            }
            // The value, or what the node holds.
            let (value, tok) = match n.is {
                Is::Object => (tn(n.kids as usize, "1 key", "{n} keys"), Tok::Punct),
                Is::Array => (tn(n.kids as usize, "1 item", "{n} items"), Tok::Punct),
                Is::Element if n.value.is_empty() => (if n.kids > 0 { tn(n.kids as usize, "1 inside", "{n} inside") } else { String::new() }, Tok::Punct),
                Is::Element | Is::Text => (one_line(&n.value), Tok::Plain),
                Is::Str => (format!("\"{}\"", one_line(&n.value)), Tok::Str),
                Is::Attr => (format!("\"{}\"", one_line(&n.value)), Tok::Str),
                Is::Num => (n.value.clone(), Tok::Num),
                Is::Word => (n.value.clone(), Tok::Keyword),
                Is::Comment => (one_line(&n.value), Tok::Comment),
            };
            let mut value_rect = None;
            if !value.is_empty() {
                let room = (row.max.x - x - 8.0).max(30.0);
                let g = elided(p, &value, key_font.clone(), ink(tok, pal), room);
                let r = Rect::from_min_size(Pos2::new(x, cy - g.size().y / 2.0), g.size());
                p.galley(r.min, g, ink(tok, pal));
                value_rect = Some(r);
            }
            if row_resp.clicked() {
                let at = row_resp.interact_pointer_pos().unwrap_or(row.min);
                let on_value = value_rect.is_some_and(|r| r.expand(4.0).contains(at)) && !matches!(n.is, Is::Object | Is::Array) && !(n.is == Is::Element && n.value.is_empty());
                let on_key = key_rect.is_some_and(|r| r.expand(4.0).contains(at));
                if on_value {
                    did = Some(Did::Copied(n.value.clone()));
                } else if on_key {
                    did = Some(Did::Copied(path_of(&tree.read, i)));
                } else if holds && tree.kept.is_none() {
                    toggle = Some(i);
                }
            }
            let tip = if holds { t("Click the name to copy its path, elsewhere to fold or open it") } else { t("Click the name to copy its path, the value to copy the value") };
            row_resp.on_hover_text_at_pointer(tip);
        }
    });
    if let Some(i) = toggle {
        tree.toggle(i);
    }
    if tree.rows.is_empty() {
        let words = if tree.kept.is_some() { t("Nothing matches.") } else { t("It holds nothing.") };
        ui.painter().text(Pos2::new(body.min.x + 12.0, body.min.y + 20.0), Align2::LEFT_CENTER, words, font(13.0), pal.faint);
    }
    did
}

/// A value on one line: its first, with an ellipsis when there are more.
fn one_line(s: &str) -> String {
    match s.split_once('\n') {
        Some((first, _)) => format!("{} …", first.trim_end()),
        None => s.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(r: &Read) -> Vec<(u16, &str, &str)> {
        r.nodes.iter().map(|n| (n.depth, n.key.as_str(), n.value.as_str())).collect()
    }

    #[test]
    fn json_keeps_its_order_and_paths_are_written_as_people_do() {
        let r = read("json", r#"{"zeta":1,"items":[{"name":"a"},{"name":"b","a key":true}],"alpha":null}"#).unwrap().unwrap();
        assert_eq!(keys(&r), [(0, "zeta", "1"), (0, "items", ""), (1, "0", ""), (2, "name", "a"), (1, "1", ""), (2, "name", "b"), (2, "a key", "true"), (0, "alpha", "null")]);
        assert_eq!(path_of(&r, 5), "items[1].name");
        assert_eq!(path_of(&r, 6), "items[1][\"a key\"]");
        assert_eq!(r.nodes[1].kids, 2);
        assert_eq!(r.nodes[1].end, 7);
        assert_eq!(r.nodes[1].is, Is::Array);
    }

    #[test]
    fn yaml_toml_and_jsonl_read_into_the_same_tree() {
        let y = read("yaml", "name: Garden\nbeds:\n  - North\n  - South\nsize: 12.5\n").unwrap().unwrap();
        assert_eq!(keys(&y), [(0, "name", "Garden"), (0, "beds", ""), (1, "0", "North"), (1, "1", "South"), (0, "size", "12.5")]);
        let tm = read("toml", "title = \"Garden\"\nwhen = 2026-03-01\n[water]\nearly = true\n").unwrap().unwrap();
        assert_eq!(keys(&tm), [(0, "title", "Garden"), (0, "when", "2026-03-01"), (0, "water", ""), (1, "early", "true")]);
        let l = read("jsonl", "{\"a\":1}\n\n{\"a\":2}\n").unwrap().unwrap();
        assert_eq!(path_of(&l, 3), "[1].a");
        assert!(read("txt", "x").is_none());
    }

    #[test]
    fn xml_reads_elements_attributes_and_text() {
        let r = read("xml", "<?xml version=\"1.0\"?><!-- news --><feed lang=\"en\"><title>Garden</title><entry id=\"1\"><b>x</b> and <i>y</i></entry><entry id=\"2\"/></feed>").unwrap().unwrap();
        let k: Vec<(u16, &str, Is)> = r.nodes.iter().map(|n| (n.depth, n.key.as_str(), n.is)).collect();
        assert_eq!(k[0], (0, "", Is::Comment));
        assert_eq!(k[1], (0, "feed", Is::Element));
        assert_eq!(k[2], (1, "lang", Is::Attr));
        assert_eq!(r.nodes[3].value, "Garden");
        let second = r.nodes.iter().position(|n| n.key == "id" && n.value == "2").unwrap();
        assert_eq!(path_of(&r, second), "/feed/entry[2]/@id");
        assert_eq!(r.nodes[1].end as usize, r.nodes.len());
    }

    #[test]
    fn broken_files_say_where() {
        let p = read("json", "{\n  \"a\": 1\n  \"b\": 2\n}").unwrap().unwrap_err();
        assert_eq!(p.line, 3);
        assert!(p.words.contains("expected"), "{}", p.words);
        let p = read("xml", "<a>\n<b></a>").unwrap().unwrap_err();
        assert_eq!(p.line, 2);
        let p = read("yaml", "a: [1, 2\nb: 3").unwrap().unwrap_err();
        assert!(p.line >= 1);
        let p = read("toml", "a = 1\nb = = 2\n").unwrap().unwrap_err();
        assert_eq!(p.line, 2);
        assert!(read("json", "{} x").unwrap().is_err());
    }

    /// Hostile nesting never overflows the stack, in a thread with a small one (as the page's).
    #[test]
    fn deep_and_huge_input_is_bounded() {
        std::thread::Builder::new()
            .stack_size(512 * 1024)
            .spawn(|| {
                for (ext, text) in [
                    ("json", "[".repeat(100_000)),
                    ("json", format!("{}{}", "[".repeat(120), "]".repeat(120))),
                    ("yaml", "[".repeat(100_000)),
                    ("yaml", "- ".repeat(5_000)),
                    ("toml", format!("a = {}", "[".repeat(100_000))),
                    ("xml", "<a>".repeat(100_000)),
                    ("xml", format!("{}{}", "<a>".repeat(5_000), "</a>".repeat(5_000))),
                    ("jsonl", "{\"a\":".repeat(50_000)),
                ] {
                    if let Some(Ok(r)) = read(ext, &text) {
                        assert!(r.nodes.iter().all(|n| (n.depth as usize) < MOST_DEPTH), "{ext}");
                    }
                }
                // Many aliases (a "billion laughs") are refused by the YAML reader.
                let laughs = "a: &a [x, x, x, x, x, x, x, x, x]\nb: &b [*a, *a, *a, *a, *a, *a, *a, *a, *a]\nc: &c [*b, *b, *b, *b, *b, *b, *b, *b, *b]\nd: &d [*c, *c, *c, *c, *c, *c, *c, *c, *c]\ne: &e [*d, *d, *d, *d, *d, *d, *d, *d, *d]\nf: &f [*e, *e, *e, *e, *e, *e, *e, *e, *e]\ng: [*f, *f, *f, *f, *f, *f, *f, *f, *f]\n";
                if let Some(Ok(r)) = read("yaml", laughs) {
                    assert!(r.nodes.len() <= MOST_NODES);
                }
                let deep_xml = format!("{}{}", "<a>".repeat(300), "</a>".repeat(300));
                let r = read("xml", &deep_xml).unwrap().unwrap();
                assert!(r.cut && r.nodes.len() == MOST_DEPTH);
            })
            .unwrap()
            .join()
            .unwrap();
    }

    #[test]
    fn the_filter_keeps_matching_paths_and_folding_hides_what_is_below() {
        let r = read("json", r#"{"a":{"b":{"c":"needle"}},"d":[1,2],"e":"other"}"#).unwrap().unwrap();
        let mut tree = Tree::new(r);
        assert_eq!(tree.rows.len(), 7);
        tree.set_all(false);
        tree.refresh();
        assert_eq!(tree.rows, [0, 3, 6]);
        tree.filter = "NEEDLE".into();
        tree.refresh();
        assert_eq!(tree.rows, [0, 1, 2]);
    }
}
