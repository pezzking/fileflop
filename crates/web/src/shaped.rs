//! Files the viewer shows in a shape of their own besides their text (plan 056): CSV and TSV as a table
//! (`view_table.rs`), JSON, YAML, TOML and XML as a tree (`view_tree.rs`). The viewer keeps the text as it
//! always did (find, copy, wrap); this is asked for beside it, read again with its tabs kept, and shown
//! instead of the text until "Text" is chosen, or while words are being found.

use crate::app::FileflopApp;
use crate::lang::{t, tf};
use crate::model::{self, Entry};
use crate::net;
use crate::theme::{font, Pal};
use crate::widgets::segmented_line;
use eframe::egui::{self, CornerRadius, Pos2, Rect, Ui};

/// Which shape a file has, by its name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    Table,
    Tree,
    Mail,
}

pub fn shape_of(name: &str) -> Option<Shape> {
    match model::ext_of(name).as_str() {
        "csv" | "tsv" => Some(Shape::Table),
        "json" | "jsonl" | "ndjson" | "geojson" | "yaml" | "yml" | "toml" | "xml" => Some(Shape::Tree),
        "eml" => Some(Shape::Mail),
        _ => None,
    }
}

pub enum State {
    NotAsked,
    Waiting,
    Table(Box<crate::view_table::Table>),
    Tree(Box<crate::view_tree::Tree>),
    Mail(Box<fileflop_shared::mailfile::MailShown>),
    /// It doesn't read (said above the text), or is too long to be read whole.
    Broken(String),
    /// Nothing to show beside the text (not a kind with a shape, empty, or it couldn't be fetched).
    No,
}

/// What the viewer keeps of it.
pub struct Slot {
    pub state: State,
    /// "Text" chosen.
    pub as_text: bool,
}

impl Default for Slot {
    fn default() -> Slot {
        Slot { state: State::NotAsked, as_text: false }
    }
}

impl Slot {
    /// There is a shape to switch to.
    pub fn ready(&self) -> bool {
        matches!(self.state, State::Table(_) | State::Tree(_) | State::Mail(_))
    }

    /// The shape is drawn instead of the text now.
    pub fn shown(&self, finding: bool) -> bool {
        self.ready() && !self.as_text && !finding
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn waiting(&self) -> bool {
        matches!(self.state, State::Waiting)
    }
}

/// The text of a file as the server reads it, tabs kept.
#[derive(serde::Deserialize)]
struct Text {
    text: String,
    cut: bool,
}

/// Turns the text of a file into its shape.
pub fn shaped(name: &str, text: &str, cut: bool) -> State {
    let ext = model::ext_of(name);
    match shape_of(name) {
        Some(Shape::Table) => {
            let sep = crate::view_table::guess_separator(text, &ext);
            let grid = crate::view_table::parse(text, sep, cut);
            if grid.head.is_empty() {
                State::No
            } else {
                State::Table(Box::new(crate::view_table::Table::new(grid)))
            }
        }
        Some(Shape::Mail) => State::No,
        Some(Shape::Tree) if cut => State::Broken(t("Too long to show as a tree: only its start was read.").into()),
        Some(Shape::Tree) => match crate::view_tree::read(&ext, text) {
            Some(Ok(r)) if r.nodes.is_empty() => State::No,
            Some(Ok(r)) => State::Tree(Box::new(crate::view_tree::Tree::new(r))),
            Some(Err(p)) => State::Broken(tf("It doesn't read as a tree: line {line}, column {column}: {words}", &[("line", &p.line), ("column", &p.column), ("words", &p.words)])),
            None => State::No,
        },
        None => State::No,
    }
}

impl FileflopApp {
    /// Asks for the shape of the file looked at, once.
    pub fn shape_ask(&mut self, e: &Entry, slot: &mut Slot) {
        if !matches!(slot.state, State::NotAsked) {
            return;
        }
        if shape_of(&e.name).is_none() {
            slot.state = State::No;
            return;
        }
        slot.state = State::Waiting;
        let (root, p) = self.read_at(&e.path);
        let (path, name) = (e.path.clone(), e.name.clone());
        if shape_of(&e.name) == Some(Shape::Mail) {
            // (A mail is read on the server: its parts decoded, its attachments counted.)
            self.get(net::url("/api/mail-file", &[("root", &root), ("path", &p)]), move |app, r: Result<fileflop_shared::mailfile::MailShown, String>| {
                let state = match r {
                    Ok(m) => State::Mail(Box::new(m)),
                    Err(e) => State::Broken(e),
                };
                if let Some(v) = app.viewer.as_mut().filter(|v| v.entry.path == path) {
                    v.shaped.state = state;
                }
            });
            return;
        }
        self.get(net::url("/api/text", &[("root", &root), ("path", &p), ("tabs", "1")]), move |app, r: Result<Text, String>| {
            let state = match r {
                Ok(text) => shaped(&name, &text.text, text.cut),
                Err(_) => State::No,
            };
            if let Some(v) = app.viewer.as_mut().filter(|v| v.entry.path == path) {
                v.shaped.state = state;
            }
        });
    }

    /// The switch between the shape and the text: "Table | Text", "Tree | Text".
    pub fn shape_switch(&mut self, ui: &mut Ui, slot: &mut Slot, find: &mut crate::find::Find) {
        let pal = self.pal;
        let shape = match slot.state {
            State::Table(_) => t("Table"),
            State::Mail(_) => t("Mail"),
            _ => t("Tree"),
        };
        let current = if slot.as_text || find.open { "text" } else { "shape" };
        if let Some(c) = segmented_line(ui, &[("shape", shape), ("text", t("Text"))], current, &pal) {
            slot.as_text = c == "text";
            if !slot.as_text {
                find.close();
            }
        }
    }

    /// Draws the shape in `area`.
    pub fn shape_show(&mut self, ui: &mut Ui, area: Rect, slot: &mut Slot, e: &Entry) {
        let pal = self.pal;
        if let State::Mail(m) = &slot.state {
            return self.mail_show(ui, area, m, e);
        }
        let copied = match &mut slot.state {
            State::Table(table) => crate::view_table::show(ui, area, table, &pal),
            State::Tree(tree) => crate::view_tree::show(ui, area, tree, &pal).map(|crate::view_tree::Did::Copied(s)| s),
            _ => None,
        };
        if let Some(text) = copied {
            ui.ctx().copy_text(text.clone());
            let shown: String = text.chars().take(60).collect();
            self.toast(tf("Copied \"{text}\"", &[("text", &shown)]));
        }
    }
}

/// When the file doesn't read as its shape, one line above its text says where; the text gets the rest.
/// (As wide as the text's sheet under it: `wide`, the whole width, else a column of at most 940.)
pub fn note_above(ui: &mut Ui, area: Rect, slot: &Slot, pal: &Pal, wide: bool) -> Rect {
    let State::Broken(words) = &slot.state else { return area };
    let width = if wide { area.width() } else { area.width().min(940.0) };
    let line = Rect::from_center_size(egui::pos2(area.center().x, area.min.y + 15.0), egui::vec2(width, 30.0));
    ui.painter().rect_filled(line, CornerRadius::same(8), crate::theme::mix(pal.card, pal.danger, 0.12));
    let g = crate::widgets::elided(ui.painter(), words, font(12.5), pal.text, line.width() - 24.0);
    ui.painter().galley(Pos2::new(line.min.x + 12.0, line.center().y - g.size().y / 2.0), g, pal.text);
    Rect::from_min_max(Pos2::new(area.min.x, line.max.y + 8.0), area.max)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_kind_finds_its_shape() {
        assert!(matches!(shaped("a.csv", "a,b\n1,2\n", false), State::Table(_)));
        assert!(matches!(shaped("a.tsv", "a\tb\n1\t2\n", false), State::Table(_)));
        assert!(matches!(shaped("a.csv", "", false), State::No));
        assert!(matches!(shaped("a.json", "{\"a\":1}", false), State::Tree(_)));
        assert!(matches!(shaped("a.json", "{\"a\":1}", true), State::Broken(_)));
        assert!(matches!(shaped("a.json", "{\"a\":", false), State::Broken(_)));
        assert!(matches!(shaped("a.json", "{}", false), State::No));
        assert!(matches!(shaped("a.txt", "x", false), State::No));
        assert!(matches!(shaped("A.YAML", "a: 1", false), State::Tree(_)));
    }
}
