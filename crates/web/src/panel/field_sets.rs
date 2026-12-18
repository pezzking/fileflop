//! The control panel's page of fields on files: the sets of fields people fill in on files (a list,
//! adding one, and the form of one set: its name, the file endings it is offered on, its fields, the fields
//! taken out). The server checks and keeps them (`crates/server/src/fields.rs`).

use crate::lang::{t, tf, tl, tn};
use crate::app::FileflopApp;
use crate::icons::Icon;
use crate::theme::font;
use crate::widgets::*;
use eframe::egui::{self, RichText, Ui};
use fileflop_shared::api::AdminOp;
use fileflop_shared::fields::{Field, FieldKind, FieldSet};

pub const PAGE: super::Page = super::Page {
    id: "fields", title: tl("Fields on files"), line: tl("Fields people fill in on files, such as an invoice's number, date and amount."), icon: Icon::List, draw: FileflopApp::field_sets_page,
    kind: super::Kind::List,
    words: &[("", &[tl("New field set"), tl("Field set")])],
    env: &[],
    tag: None,
    unsaved: None,
};

/// The page's own state.
#[derive(Default)]
pub struct FieldSetsForm {
    /// The set being made or changed.
    pub open: Option<Draft>,
    pub error: Option<String>,
}

/// A set as typed, not saved yet.
pub struct Draft {
    set: FieldSet,
    endings: String,
    /// The choices of each field, as typed (with commas), beside `set.fields`.
    choices: Vec<String>,
}

impl Draft {
    fn of(s: &FieldSet) -> Draft {
        Draft { set: s.clone(), endings: s.endings.join(", "), choices: s.fields.iter().map(|f| f.choices.join(", ")).collect() }
    }

    fn new_set() -> Draft {
        let mut d = Draft::of(&FieldSet { id: String::new(), name: String::new(), endings: Vec::new(), fields: Vec::new() });
        d.add_field();
        d
    }

    fn add_field(&mut self) {
        self.set.fields.push(Field { id: String::new(), name: String::new(), kind: FieldKind::Text, choices: Vec::new(), removed: false });
        self.choices.push(String::new());
    }

    /// The set to send.
    fn to_send(&self) -> FieldSet {
        let list = |t: &str| t.split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect::<Vec<_>>();
        let mut s = self.set.clone();
        s.endings = self.endings.split(|c: char| c == ',' || c.is_whitespace()).map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect();
        for (f, c) in s.fields.iter_mut().zip(&self.choices) {
            f.choices = if f.kind == FieldKind::Choice { list(c) } else { Vec::new() };
        }
        s
    }
}

/// A set in a few words: "4 fields · offered on pdf".
fn set_words(s: &FieldSet) -> String {
    let n = s.shown().count();
    let mut w = tn(n, "1 field", "{n} fields");
    if !s.endings.is_empty() {
        w.push_str(" · ");
        w.push_str(&tf("offered on {endings}", &[("endings", &s.endings.join(", "))]));
    }
    let out = s.fields.len() - n;
    if out > 0 {
        w.push_str(" · ");
        w.push_str(&tf("{n} hidden", &[("n", &out)]));
    }
    w
}

impl FileflopApp {
    fn field_sets_page(&mut self, ui: &mut Ui) {
        if self.forms.field_sets.open.is_some() {
            return self.field_set_form(ui);
        }
        let pal = self.pal;
        let sets = self.field_sets().to_vec();
        let mut open = None;
        let mut new = false;
        card(ui, &pal, |ui| {
            ui.set_min_width(ui.available_width());
            if sets.is_empty() {
                new = empty_state(ui, PAGE.icon, t("No field sets yet"), t("A field set is filled in from a file's details, can be searched (number:2026-014) and shown as columns of the list."), Some(t("New field set")), &pal);
                return;
            }
            let n = sets.len();
            new = list_head(ui, &tn(n, "1 field set", "{n} field sets"), Some(t("New field set")), &pal);
            let fit = fit_table(ui.available_width(), 40.0, 36.0, 200.0, &[], &[]);
            ui.spacing_mut().item_spacing.y = 2.0;
            for s in &sets {
                let row = RowLook { mark: RowMark::Icon(Icon::List), name: &s.name, off: false, tags: &[], second: &set_words(s), cells: &[] };
                if list_row(ui, &fit, &row, true, &pal).clicked() {
                    open = Some(s.clone());
                }
            }
        });
        if new {
            self.forms.field_sets = FieldSetsForm { open: Some(Draft::new_set()), error: None };
        } else if let Some(s) = open {
            self.forms.field_sets = FieldSetsForm { open: Some(Draft::of(&s)), error: None };
        }
    }

    fn field_set_form(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let esc = self.esc_goes_back();
        let (title, line) = match self.forms.field_sets.open.as_ref() {
            Some(d) if !d.set.id.is_empty() => (self.field_sets().iter().find(|s| s.id == d.set.id).map(|s| s.name.clone()).unwrap_or_else(|| d.set.name.clone()), t("Fields people fill in on files of these types.")),
            _ => (t("New field set").to_string(), t("Fields people fill in on files, such as an invoice's number, date and amount.")),
        };
        if view_head(ui, t("Fields on files"), &title, &[], line, None, esc, &pal) {
            self.forms.field_sets = FieldSetsForm::default();
            return;
        }
        let form = &mut self.forms.field_sets;
        let Some(d) = form.open.as_mut() else { return };
        let is_new = d.set.id.is_empty();
        let mut save = false;
        let mut remove = false;
        card(ui, &pal, |ui| {
            ui.set_min_width(ui.available_width());
            field(ui, t("Name"), &mut d.set.name, false, t("For example Invoice"), &pal);
            ui.add_space(6.0);
            field(ui, t("File types"), &mut d.endings, false, t("For example pdf, jpg"), &pal);
            small(ui, t("Offered by itself on files of these types. Left empty, it is added to a file by hand, with Add details."), &pal);
            ui.add_space(10.0);
            caption(ui, t("Fields"), &pal);
            let mut drop = None;
            for i in 0..d.set.fields.len() {
                if d.set.fields[i].removed {
                    continue;
                }
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                    let f = &mut d.set.fields[i];
                    ui.add(egui::TextEdit::singleline(&mut f.name).hint_text(t("Its name")).desired_width(190.0).font(font(13.5)).margin(egui::Margin::symmetric(8, 5)));
                    if f.id.is_empty() {
                        // A new field: its kind can be chosen (afterwards it stays).
                        let b = soft_button(ui, f.kind.label(), Some(Icon::Down), &pal, false);
                        egui::Popup::menu(&b).show(|ui| {
                            ui.set_min_width(170.0);
                ui.set_max_width(170.0);
                            ui.spacing_mut().item_spacing.y = 1.0;
                            for k in FieldKind::ALL {
                                if tick_row(ui, k.label(), "", k == f.kind, &pal) {
                                    f.kind = k;
                                    ui.close();
                                }
                            }
                        });
                    } else {
                        tag(ui, f.kind.label(), &pal);
                    }
                    if icon_button(ui, Icon::Close, t("Hide this field"), &pal, false, true).clicked() {
                        drop = Some(i);
                    }
                });
                if d.set.fields[i].kind == FieldKind::Choice {
                    ui.add(egui::TextEdit::singleline(&mut d.choices[i]).hint_text(t("The choices, with commas: Open, Paid, Late")).desired_width(f32::INFINITY).font(font(13.0)).margin(egui::Margin::symmetric(8, 5)));
                }
            }
            if let Some(i) = drop {
                if d.set.fields[i].id.is_empty() {
                    d.set.fields.remove(i);
                    d.choices.remove(i);
                } else {
                    d.set.fields[i].removed = true;
                }
            }
            ui.add_space(6.0);
            if soft_button(ui, t("Add a field"), Some(Icon::Plus), &pal, false).clicked() {
                d.add_field();
            }
            // Taken out: hidden on files, their values kept.
            let out: Vec<usize> = (0..d.set.fields.len()).filter(|i| d.set.fields[*i].removed).collect();
            if !out.is_empty() {
                ui.add_space(10.0);
                caption(ui, t("Hidden fields"), &pal);
                small(ui, t("Files keep their values, unseen, until the field set is deleted. Show one again to see them."), &pal);
                for i in out {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                        let f = &d.set.fields[i];
                        ui.label(RichText::new(format!("{} ({})", f.name, f.kind.label().to_lowercase())).font(font(13.5)).color(pal.subtle));
                        if soft_button(ui, t("Show again"), Some(Icon::Restore), &pal, false).clicked() {
                            d.set.fields[i].removed = false;
                        }
                    });
                }
            }
            if !is_new {
                small(ui, t("Saved changes count from now on. A hidden field's values stay."), &pal);
            }
            if let Some(e) = &form.error {
                note(ui, e, true, &pal);
            }
            ui.add_space(8.0);
            // (Enter in a one-line field makes a new one, as the button does.)
            if is_new && enter_submits(ui) {
                save = true;
            }
            if primary_button(ui, if is_new { t("Create field set") } else { t("Save") }, None, None).clicked() {
                save = true;
            }
        });
        // (Last, alone at the right under a line; what it means is asked in a dialog.)
        if !is_new && view_end(ui, t("Delete field set"), None, &pal) {
            remove = true;
        }
        let done = |app: &mut FileflopApp, r: Result<(), String>| match r {
            Ok(()) => app.forms.field_sets = FieldSetsForm::default(),
            Err(e) => app.forms.field_sets.error = Some(e),
        };
        if save {
            let set = d.to_send();
            self.admin_op(AdminOp::SaveFieldSet(set), done);
        } else if remove {
            self.dialog = Some(crate::app::Dialog::RemoveFieldSet { id: d.set.id.clone(), name: d.set.name.clone() });
        }
    }

    /// Deletes a field set and its values (asked first in `Dialog::RemoveFieldSet`).
    pub fn remove_field_set(&mut self, id: String) {
        self.admin_op(AdminOp::RemoveFieldSet { id }, |app, r| match r {
            Ok(()) => app.forms.field_sets = FieldSetsForm::default(),
            Err(e) => app.forms.field_sets.error = Some(e),
        });
    }
}
