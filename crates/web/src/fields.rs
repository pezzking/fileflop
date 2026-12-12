//! Fields of one's own on the page: a file's fields in the details panel ("Add details"), the fields
//! the list can show as columns, and searching by a field. The sets come with the state
//! (`ServerSettings::field_sets`); the server checks every value (`crates/server/src/fields.rs`).

use crate::app::FileflopApp;
use crate::icons::Icon;
use crate::model::Entry;
use crate::theme::font;
use crate::widgets::*;
use eframe::egui::{self, Margin, RichText, Sense, Ui};
use fileflop_shared::api::Op;
use fileflop_shared::fields::{self, Field, FieldKind, FieldSet, FileFields};
use std::collections::BTreeMap;
use std::path::Path;

/// What is being typed in a file's fields, before it is sent (a field's text while it has the focus).
#[derive(Default)]
pub struct FieldsState {
    /// "file\nset\nfield" → the text typed.
    typing: BTreeMap<String, String>,
}

impl FileflopApp {
    /// The sets of fields there are (empty before signing in).
    pub fn field_sets(&self) -> &[FieldSet] {
        self.state.as_ref().map(|s| s.server.field_sets.as_slice()).unwrap_or(&[])
    }

    /// The values a file has (by its path in the notes).
    pub fn field_values(&self, rel: &str) -> Option<&FileFields> {
        self.meta.fields.get(rel)
    }

    /// The fields in the details panel: the sets the file has, and those tied to its ending; "Add details"
    /// gives it another.
    pub fn fields_detail(&mut self, ui: &mut Ui, e: &Entry) {
        if e.is_dir || self.field_sets().is_empty() {
            return;
        }
        let pal = self.pal;
        let rel = self.rel(&e.path);
        let has = self.field_values(&rel).cloned().unwrap_or_default();
        let sets: Vec<FieldSet> = self.field_sets().to_vec();
        let shown: Vec<&FieldSet> = sets.iter().filter(|s| has.contains_key(&s.id) || s.fits(&e.name)).collect();
        let writable = self.writable();
        for s in &shown {
            ui.horizontal(|ui| {
                caption(ui, &s.name, &pal);
                if writable && has.contains_key(&s.id) {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.add_space(8.0);
                        let r = ui.add(egui::Label::new(RichText::new("Take off").font(font(11.5)).color(pal.faint)).sense(Sense::click()));
                        if r.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text("Take this set and its values off the file").clicked() {
                            self.op(Op::Fields { path: e.path.clone(), set: s.id.clone(), values: BTreeMap::new(), remove: true }, |_, _| {});
                        }
                    });
                }
            });
            ui.add_space(2.0);
            let values = has.get(&s.id).cloned().unwrap_or_default();
            for f in s.shown() {
                let stored = values.get(&f.id).cloned().unwrap_or_default();
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    let (cell, _) = ui.allocate_exact_size(egui::vec2(80.0, if writable { 26.0 } else { 18.0 }), Sense::hover());
                    let g = elided(ui.painter(), &f.name, font(12.5), pal.faint, 76.0);
                    ui.painter().galley(egui::pos2(cell.min.x, cell.center().y - g.size().y / 2.0), g, pal.faint);
                    if writable {
                        if let Some(v) = self.field_input(ui, &rel, s, f, &stored) {
                            self.send_field(&e.path, &s.id, &f.id, v);
                        }
                    } else {
                        let words = if stored.is_empty() { "—".to_string() } else { fields::shown_value(f, &stored) };
                        ui.add(egui::Label::new(RichText::new(words).font(font(12.5)).color(pal.text)).wrap());
                    }
                });
            }
            ui.add_space(10.0);
        }
        let others: Vec<&FieldSet> = sets.iter().filter(|s| !shown.iter().any(|x| x.id == s.id)).collect();
        if writable && !others.is_empty() {
            let b = soft_button(ui, "Add details", Some(Icon::Plus), &pal, false).on_hover_text("Give this file a set of fields");
            egui::Popup::menu(&b).show(|ui| {
                ui.set_min_width(200.0);
                ui.set_max_width(200.0);
                ui.spacing_mut().item_spacing.y = 1.0;
                for s in others {
                    if menu_row(ui, Icon::List, &s.name, &pal, false) {
                        self.op(Op::Fields { path: e.path.clone(), set: s.id.clone(), values: BTreeMap::new(), remove: false }, |_, _| {});
                    }
                }
            });
            ui.add_space(12.0);
        }
    }

    /// One field to fill in. Gives back a value to send: at once for yes or no and a list; for typing, when
    /// the line loses the focus or Enter is pressed.
    fn field_input(&mut self, ui: &mut Ui, rel: &str, s: &FieldSet, f: &Field, stored: &str) -> Option<String> {
        let pal = self.pal;
        let w = ui.available_width() - 8.0;
        match f.kind {
            FieldKind::YesNo => {
                let current = stored.to_string();
                segmented(ui, &[("yes", "Yes"), ("no", "No")], &current, &pal).map(|v| if v == current { String::new() } else { v })
            }
            FieldKind::Choice => {
                let words = if stored.is_empty() { "Choose…" } else { stored };
                let b = soft_button(ui, words, Some(Icon::Down), &pal, false);
                let mut picked = None;
                egui::Popup::menu(&b).show(|ui| {
                    ui.set_min_width(180.0);
                ui.set_max_width(180.0);
                    ui.spacing_mut().item_spacing.y = 1.0;
                    for c in &f.choices {
                        if tick_row(ui, c, "", c == stored, &pal) {
                            picked = Some(if c == stored { String::new() } else { c.clone() });
                            ui.close();
                        }
                    }
                });
                picked
            }
            FieldKind::Text | FieldKind::Number | FieldKind::Date => {
                let key = format!("{rel}\n{}\n{}", s.id, f.id);
                let mut text = self.own_fields.typing.get(&key).cloned().unwrap_or_else(|| stored.to_string());
                let hint = match f.kind {
                    FieldKind::Number => "Like 12.50",
                    FieldKind::Date => "Like 2027-03-31",
                    _ => "",
                };
                let r = ui.add(egui::TextEdit::singleline(&mut text).hint_text(RichText::new(hint).color(pal.faint)).desired_width(w).font(font(12.5)).margin(Margin::symmetric(8, 4)).char_limit(fields::MAX_VALUE));
                if r.changed() {
                    self.own_fields.typing.insert(key.clone(), text.clone());
                }
                if r.lost_focus() {
                    if let Some(t) = self.own_fields.typing.remove(&key) {
                        if t.trim() != stored {
                            return Some(t);
                        }
                    }
                }
                None
            }
        }
    }

    fn send_field(&mut self, path: &Path, set: &str, field: &str, value: String) {
        let values = BTreeMap::from([(field.to_string(), value)]);
        self.op(Op::Fields { path: path.to_path_buf(), set: set.to_string(), values, remove: false }, |_, _| {});
    }

    /// The fields the list shows as columns, while they are there: (column id, field).
    pub fn field_columns(&self) -> Vec<(String, Field)> {
        let sets = self.field_sets();
        self.settings.col_fields.iter().filter_map(|id| fields::column(sets, id).map(|(_, f)| (id.clone(), f.clone()))).collect()
    }

    /// A file's value of a column, as shown.
    pub fn column_value(&self, rel: &str, column: &str, f: &Field) -> String {
        let Some((set, field)) = column.split_once('/') else { return String::new() };
        self.field_values(rel).and_then(|v| v.get(set)).and_then(|v| v.get(field)).map(|v| fields::shown_value(f, v)).unwrap_or_default()
    }

    /// The fields in the menu of columns, to switch on and off (at most `MAX_COLUMNS`).
    pub fn field_column_menu(&mut self, ui: &mut Ui, toggle: fn(&mut Ui, bool, &str, &crate::theme::Pal) -> bool) {
        let sets = self.field_sets().to_vec();
        if sets.is_empty() {
            return;
        }
        let pal = self.pal;
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.add_space(8.0);
            caption(ui, "Fields", &pal);
        });
        let mut changed = false;
        for s in &sets {
            for f in s.shown() {
                let id = fields::column_id(&s.id, &f.id);
                let on = self.settings.col_fields.contains(&id);
                let label = if sets.len() > 1 { format!("{} · {}", f.name, s.name) } else { f.name.clone() };
                if toggle(ui, on, &label, &pal) {
                    if on {
                        self.settings.col_fields.retain(|x| *x != id);
                    } else {
                        self.settings.col_fields.push(id);
                    }
                    changed = true;
                }
            }
        }
        // Only those still there are kept; the newest ones when there are too many.
        let keep: Vec<String> = self.settings.col_fields.iter().filter(|id| fields::column(&sets, id).is_some()).cloned().collect();
        let skip = keep.len().saturating_sub(fields::MAX_COLUMNS);
        let keep: Vec<String> = keep.into_iter().skip(skip).collect();
        if keep != self.settings.col_fields {
            self.settings.col_fields = keep;
            changed = true;
        }
        if changed {
            self.save_settings();
        }
    }

    /// Whether an entry answers the field words of a search (`number:2026-014`); all of them must.
    pub fn answers_fields(&self, rel: &str, words: &[fields::FieldWord]) -> bool {
        words.iter().all(|w| fields::matches(self.field_values(rel), self.field_sets(), w))
    }
}

/// A cell of the list showing a field's value.
pub fn cell(p: &egui::Painter, x: f32, y: f32, text: &str, w: f32, pal: &crate::theme::Pal) {
    if text.is_empty() {
        return;
    }
    let g = elided(p, text, font(13.0), pal.subtle, w - 10.0);
    p.galley(egui::pos2(x, y - g.size().y / 2.0), g, pal.subtle);
}

/// A column's name in the list's head.
pub fn head(p: &egui::Painter, x: f32, y: f32, name: &str, w: f32, pal: &crate::theme::Pal) {
    let g = elided(p, name, font(12.0), pal.faint, w - 10.0);
    p.galley(egui::pos2(x, y - g.size().y / 2.0), g, pal.faint);
}
