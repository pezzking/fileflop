//! The other screens: sharing links, the trash, settings, looking at one file, and the dialogs.

use crate::theme::display;
use crate::app::{Action, Dialog, FileflopApp, PasswordPick, ViewContent, TOAST_SECONDS};
use crate::find::{Find, KeyDid};
use crate::icons::{self, Icon};
use crate::lang::{t, tf, tn, tnf};
use crate::model::{self, Entry, Kind};
use crate::theme::{self, font, mono};
use crate::views::paint_texture;
use crate::widgets::*;
use eframe::egui::{self, Align, Align2, Color32, CornerRadius, Frame, Layout, Margin, Pos2, Rect, RichText, ScrollArea, Sense, Stroke, StrokeKind, Ui};

/// Are the long lines of a text file that is looked at wrapped? The person's choice, or what fits the kind:
/// prose wraps, code and tables of values don't (Markdown shown as its text wraps).
fn text_wraps(choice: u8, e: &Entry, md: bool) -> bool {
    match choice {
        1 => true,
        2 => false,
        _ => md || !(e.kind == Kind::Code || matches!(model::ext_of(&e.name).as_str(), "csv" | "tsv" | "log")),
    }
}

/// Whether a browser shows the file in a tab of its own (pictures, films, sound, PDFs, text). An ending
/// Fileflop doesn't know goes as text, which is often what it is.
fn in_browser(e: &Entry) -> bool {
    let x = fileflop_shared::endings::of(&e.name);
    x.shown_as.is_some() || x.as_text || x.kind == Kind::Other
}

/// My settings has two columns from this width on, and gets no wider than the second.
const SETTINGS_TWO: f32 = 940.0;
const SETTINGS_WIDE: f32 = 1500.0;

fn page_title(ui: &mut Ui, title: &str, line: &str, pal: &theme::Pal) {
    ui.add_space(2.0);
    ui.label(RichText::new(title).font(display(22.0)).color(pal.text));
    if !line.is_empty() {
        ui.label(RichText::new(line).font(font(13.5)).color(pal.subtle));
    }
    ui.add_space(12.0);
}

impl FileflopApp {
    // ───────────────────────── shared by me ─────────────────────────

    /// What the person shares: folders with other people, and sharing links.
    pub fn shared_page(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let out = ScrollArea::vertical().id_salt("shared").auto_shrink([false, false]).show(ui, |ui| {
            ui.set_max_width(ui.available_width().min(860.0));
            page_title(ui, t("Shared by me"), t("Folders you share with people here, and links anyone can use."), &pal);
            self.people_shares(ui);
            ui.add_space(18.0);
            caption(ui, t("Sharing links"), &pal);
            ui.add(egui::Label::new(RichText::new(t("Whoever has a link can download that file or folder, without signing in.")).font(font(13.0)).color(pal.subtle)).wrap());
            ui.add_space(8.0);

            let server = self.server_settings();
            let admin = self.is_admin();
            card(ui, &pal, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal(|ui| {
                    let (dot, _) = ui.allocate_exact_size(egui::vec2(14.0, 20.0), Sense::hover());
                    ui.painter().circle_filled(dot.center(), 5.0, if server.sharing { pal.good } else { pal.faint });
                    let line = if server.sharing {
                        tf("Sharing is on. Links start with {address}", &[("address", &self.link_address(""))])
                    } else if admin {
                        t("Sharing links are off. They are kept, but nobody can use them. An admin can switch them on in the control panel, on the Sharing links page.").to_string()
                    } else {
                        t("Sharing links are off. They are kept, but nobody can use them. An admin can switch them on.").to_string()
                    };
                    ui.add(egui::Label::new(RichText::new(line).font(font(13.5)).color(pal.text)).wrap());
                });
            });
            ui.add_space(12.0);

            if self.meta.links.is_empty() {
                ui.add_space(40.0);
                ui.vertical_centered(|ui| {
                    let (r, _) = ui.allocate_exact_size(egui::vec2(92.0, 92.0), Sense::hover());
                    ui.painter().circle_filled(r.center(), 46.0, pal.card);
                    ui.painter().circle_stroke(r.center(), 46.0, Stroke::new(1.0, pal.border));
                    icons::draw(ui.painter(), r.shrink(26.0), Icon::Link, pal.accent);
                    ui.add_space(10.0);
                    ui.label(RichText::new(t("No links here yet")).font(font(17.0)).color(pal.text));
                    ui.label(RichText::new(t("Right-click a file or folder and choose \"Sharing link…\".")).font(font(13.5)).color(pal.subtle));
                });
                return;
            }

            let now = model::now();
            let links = self.link_entries();
            for (link, entry) in links.iter() {
                let path = model::abs(&self.home, &link.path);
                let gone = entry.is_none() && self.index_ready;
                when_seen(ui, egui::Id::unique(("link", &link.token)), |ui| {
                let address = self.link_address(&link.token);
                card(ui, &pal, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.horizontal(|ui| {
                        let (icon, _) = ui.allocate_exact_size(egui::vec2(46.0, 46.0), Sense::hover());
                        match &entry {
                            Some(e) => match self.thumbs.get(e) {
                                Some(tex) => paint_texture(ui, &tex, icon, true, 8),
                                None if e.is_dir => theme::folder_art(ui.painter(), icon, &pal),
                                None => theme::file_art(ui.painter(), icon, e.kind, &model::ext_of(&e.name), &pal),
                            },
                            None => theme::file_art(ui.painter(), icon, model::kind_of(&link.path, false), "", &pal),
                        }
                        ui.add_space(4.0);
                        // The buttons' room is kept free first, so the words give way in a small window (and in a
                        // language with longer words) instead of running under the buttons.
                        let buttons_w = [t("Copy link"), t("Revoke")].iter().map(|l| text_width(ui.painter(), l, font(13.5)) + 46.0 + 6.0).sum::<f32>() + if gone { 0.0 } else { 38.0 } + 8.0;
                        ui.allocate_ui_with_layout(egui::vec2((ui.available_width() - buttons_w).max(60.0), 46.0), Layout::top_down(Align::Min), |ui| {
                            ui.spacing_mut().item_spacing.y = 3.0;
                            let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                            ui.add(egui::Label::new(RichText::new(name).font(font(15.0)).color(pal.text)).truncate());
                            let state = if gone {
                                (t("The file is gone").to_string(), pal.danger)
                            } else if link.expired(now) {
                                (t("Ended").to_string(), pal.danger)
                            } else {
                                match link.expires {
                                    Some(at) => (tf("Ends {when}", &[("when", &model::human_time(at))]), pal.subtle),
                                    None => (t("Never ends").to_string(), pal.subtle),
                                }
                            };
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                ui.label(RichText::new(state.0).font(font(12.5)).color(state.1));
                                ui.add(egui::Label::new(RichText::new(format!("·  {}  ·  {}", tn(link.downloads, "1 download", "{n} downloads"), tf("made {when}", &[("when", &model::human_time(link.created))]))).font(font(12.5)).color(pal.subtle)).truncate());
                            });
                            ui.add(egui::Label::new(RichText::new(&address).font(mono(12.0)).color(pal.accent)).truncate());
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            if soft_button(ui, t("Revoke"), Some(Icon::Close), &pal, true).on_hover_text(t("The link stops working")).clicked() {
                                self.actions.push(Action::StopLink(link.token.clone()));
                            }
                            if soft_button(ui, t("Copy link"), Some(Icon::Copy), &pal, false).clicked() {
                                ui.ctx().copy_text(address.clone());
                                self.toast(t("Link copied"));
                            }
                            if !gone && icon_button(ui, Icon::Pencil, t("Change when it ends"), &pal, false, true).clicked() {
                                self.dialog = Some(Dialog::Share { rel: link.path.clone(), days: self.link_days() });
                            }
                        });
                    });
                });
                });
                ui.add_space(8.0);
            }
            ui.add_space(12.0);
        });
        self.page_scrolls(&out);
    }

    /// The folders the person shares with other people, each with "End it".
    fn people_shares(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        caption(ui, t("With people"), &pal);
        ui.add_space(4.0);
        if self.my_shares.is_empty() {
            card(ui, &pal, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal(|ui| {
                    let (icon, _) = ui.allocate_exact_size(egui::vec2(28.0, 28.0), Sense::hover());
                    icons::draw(ui.painter(), icon.shrink(4.0), Icon::People, pal.accent);
                    ui.add(egui::Label::new(RichText::new(if self.roots.iter().any(|r| r.kind == fileflop_shared::api::RootKind::Home) { t("No folder is shared with people yet. Right-click a folder in My files and choose \"Share with people…\".") } else { t("No folder is shared with people: only folders of one's own files can be, and My files is switched off here.") }).font(font(13.5)).color(pal.subtle)).wrap());
                });
            });
            return;
        }
        let mut shares = self.my_shares.clone();
        shares.sort_by_cached_key(|s| (model::NaturalKey::new(&s.path), s.receiver()));
        for s in shares {
            card(ui, &pal, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal(|ui| {
                    let (icon, _) = ui.allocate_exact_size(egui::vec2(40.0, 40.0), Sense::hover());
                    theme::folder_art(ui.painter(), icon, &pal);
                    ui.add_space(4.0);
                    // The button first (from the right), so a long name gives way in a small window.
                    let button_w = 92.0;
                    let text_w = (ui.available_width() - button_w - 8.0).max(60.0);
                    ui.allocate_ui_with_layout(egui::vec2(text_w, 40.0), Layout::top_down(Align::Min), |ui| {
                        ui.spacing_mut().item_spacing.y = 3.0;
                        let name = s.path.rsplit('/').next().unwrap_or(&s.path).to_string();
                        ui.add(egui::Label::new(RichText::new(name).font(font(15.0)).color(pal.text)).truncate());
                        let holes: [(&str, &dyn std::fmt::Display); 2] = [("who", &s.receiver()), ("when", &model::human_time(s.made))];
                        let line = if s.writable { tf("{who} can edit  ·  shared {when}", &holes) } else { tf("{who} can view  ·  shared {when}", &holes) };
                        ui.add(egui::Label::new(RichText::new(line).font(font(12.5)).color(pal.subtle)).truncate());
                        if !s.there {
                            ui.label(RichText::new(t("The folder isn't there now")).font(font(12.5)).color(pal.danger));
                        } else {
                            let place = s.path.trim_start_matches('/').rsplit_once('/').map(|(dir, _)| tf("My files / {folder}", &[("folder", &dir.replace('/', " / "))])).unwrap_or_else(|| t("My files").into());
                            ui.add(egui::Label::new(RichText::new(place).font(font(12.0)).color(pal.faint)).truncate());
                        }
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if soft_button(ui, t("End it"), Some(Icon::Close), &pal, true).on_hover_text(tf("{who} no longer sees it", &[("who", &s.receiver())])).clicked() {
                            self.actions.push(Action::EndShare(s.id.clone()));
                        }
                    });
                });
            });
            ui.add_space(8.0);
        }
    }

    // ───────────────────────── the trash ─────────────────────────

    pub fn trash_page(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let out = ScrollArea::vertical().id_salt("trash").auto_shrink([false, false]).show(ui, |ui| {
            ui.set_max_width(ui.available_width().min(860.0));
            ui.horizontal(|ui| {
                ui.vertical(|ui| page_title(ui, t("Trash"), t("Deleted things wait here until you empty the trash."), &pal));
                ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                    ui.add_space(2.0);
                    if !self.meta.trash.is_empty() && self.may().empty_trash && soft_button(ui, t("Empty the trash"), Some(Icon::Trash), &pal, true).clicked() {
                        self.dialog = Some(Dialog::EmptyTrash);
                    }
                });
            });
            if self.meta.trash.is_empty() {
                ui.add_space(40.0);
                ui.vertical_centered(|ui| {
                    let (r, _) = ui.allocate_exact_size(egui::vec2(92.0, 92.0), Sense::hover());
                    ui.painter().circle_filled(r.center(), 46.0, pal.card);
                    ui.painter().circle_stroke(r.center(), 46.0, Stroke::new(1.0, pal.border));
                    icons::draw(ui.painter(), r.shrink(26.0), Icon::Trash, pal.accent);
                    ui.add_space(10.0);
                    ui.label(RichText::new(t("The trash is empty")).font(font(17.0)).color(pal.text));
                });
                return;
            }
            let items = self.trash_newest_first();
            for &k in items.iter() {
                let id = self.meta.trash[k].id.clone();
                // (Only the ones in sight are drawn: the trash can hold many.)
                when_seen(ui, egui::Id::unique(("trash", &id)), |ui| {
                let item = self.meta.trash[k].clone();
                card(ui, &pal, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.horizontal(|ui| {
                        let (icon, _) = ui.allocate_exact_size(egui::vec2(40.0, 40.0), Sense::hover());
                        if item.is_dir {
                            theme::folder_art(ui.painter(), icon, &pal);
                        } else {
                            theme::file_art(ui.painter(), icon, model::kind_of(&item.name, false), "", &pal);
                        }
                        ui.add_space(4.0);
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 3.0;
                            ui.label(RichText::new(&item.name).font(font(15.0)).color(pal.text));
                            let from = std::path::Path::new(&item.from).parent().map(|p| p.to_string_lossy().replace('/', " / ")).filter(|s| !s.is_empty());
                            let place = match from {
                                Some(f) => format!("{} / {f}", self.root_name()),
                                None => self.root_name(),
                            };
                            ui.label(RichText::new(format!("{}  ·  {}", tf("Was in {place}  ·  deleted {when}", &[("place", &place), ("when", &model::human_time(item.deleted))]), model::human_size(item.size))).font(font(12.5)).color(pal.subtle));
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            if self.may().empty_trash && soft_button(ui, t("Delete for good"), None, &pal, true).clicked() {
                                self.dialog = Some(Dialog::Purge { id: item.id.clone(), name: item.name.clone() });
                            }
                            if soft_button(ui, t("Put back"), Some(Icon::Restore), &pal, false).clicked() {
                                self.actions.push(Action::Restore(item.id.clone()));
                            }
                        });
                    });
                });
                });
                ui.add_space(8.0);
            }
            ui.add_space(12.0);
        });
        self.page_scrolls(&out);
    }

    // ───────────────────────── settings ─────────────────────────

    pub fn settings_page(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        // (Everything below the title is on cards.)
        self.page_reaches(0.0);
        ScrollArea::vertical().id_salt("settings").auto_shrink([false, false]).show(ui, |ui| {
            let room = ui.available_width();
            ui.set_max_width(room.min(760.0));
            page_title(ui, t("My settings"), "", &pal);

            // A person's own things. What only admins change is in the control panel; a member also
            // has their mounts here (the tab only when there is one, or they may add one).
            let admin = self.is_admin();
            let storage_tab = self.may_add_storage() || !self.admin.mounts.is_empty();
            if admin || !storage_tab {
                self.forms.tab = 0;
            } else {
                if let Some(pick) = segmented(ui, &[("0", t("General")), ("1", t("External storage"))], &self.forms.tab.to_string(), &pal) {
                    self.forms.tab = pick.parse().unwrap_or(0);
                    self.load_admin();
                }
                ui.add_space(10.0);
                if self.forms.tab == 1 {
                    self.mounts(ui);
                    ui.add_space(18.0);
                    return;
                }
            }

            // With room for it, two columns: who you are and what gets in as you; and how things look and behave.
            // The first reads from the top: version, account, agent, keys. In a narrow window all are below each other.
            ui.set_max_width(room.min(SETTINGS_WIDE));
            if room >= SETTINGS_TWO {
                two_columns(
                    ui,
                    self,
                    |app, ui| {
                        app.settings_me(ui);
                        app.my_sign_ins_card(ui);
                    },
                    |app, ui| app.settings_ways(ui),
                );
            } else {
                self.settings_me(ui);
                self.settings_ways(ui);
                self.my_sign_ins_card(ui);
            }
            ui.add_space(18.0);
        });
    }

    /// Settings: the version, the account, the agent and the keys.
    fn settings_me(&mut self, ui: &mut Ui) {
        self.version_card(ui);
        ui.add_space(10.0);
        self.account_card(ui);
        ui.add_space(10.0);
        self.agents_card(ui);
        ui.add_space(10.0);
        self.my_keys_card(ui);
        ui.add_space(10.0);
    }

    /// Settings: the language, looks, mail and downloads.
    fn settings_ways(&mut self, ui: &mut Ui) {
        self.language_card(ui);
        ui.add_space(10.0);
        self.looks_card(ui);
        ui.add_space(10.0);
        self.side_list_card(ui);
        ui.add_space(10.0);
        self.mail_me_card(ui);
        ui.add_space(10.0);
        self.encrypt_card(ui);
        ui.add_space(10.0);
    }

    /// Settings: which Fileflop this is, where it comes from, and for admins whether a newer one is out.
    fn version_card(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        card(ui, &pal, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(egui::vec2(64.0, 64.0), Sense::hover());
                egui::Image::new(&self.logo).paint_at(ui, r);
                ui.add_space(6.0);
                ui.vertical(|ui| {
                    ui.label(RichText::new("Fileflop").font(display(18.0)).color(pal.text));
                    let server_version = self.state.as_ref().map(|s| s.version.clone()).unwrap_or_default();
                    ui.label(RichText::new(tf("Version {version}  ·  your files, tidy and close at hand", &[("version", &server_version)])).font(font(12.5)).color(pal.subtle));
                    // Where Fileflop comes from; and for admins, whether a newer version is out.
                    let newest = self.state.as_ref().and_then(|s| s.newest.clone());
                    let admin = self.state.as_ref().and_then(|s| s.me.as_ref()).map(|m| m.admin).unwrap_or(false);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        let link = |ui: &mut Ui, text: &str, to: &str| {
                            let r = ui.add(egui::Label::new(RichText::new(text).font(font(12.5)).color(pal.accent)).sense(Sense::click()));
                            if r.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(to).clicked() {
                                ui.ctx().open_url(egui::OpenUrl::new_tab(to));
                            }
                        };
                        link(ui, "github.com/pezzking/fileflop", "https://github.com/pezzking/fileflop");
                        if admin {
                            let dot = |ui: &mut Ui| ui.label(RichText::new("·").font(font(12.5)).color(pal.subtle));
                            dot(ui);
                            match newest {
                                Some(v) if v != server_version => {
                                    link(ui, &tf("Version {version} is out: what is new", &[("version", &v)]), &format!("https://github.com/pezzking/fileflop/releases/tag/v{v}"));
                                }
                                Some(_) => {
                                    ui.label(RichText::new(t("This is the newest version")).font(font(12.5)).color(pal.subtle));
                                }
                                None => {
                                    ui.label(RichText::new(t("Newest version: not known")).font(font(12.5)).color(pal.subtle));
                                }
                            }
                        }
                    });
                });
            });
        });
    }

    /// Settings: who is signed in, the password, "Sign out".
    fn account_card(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        card(ui, &pal, |ui| {
            ui.set_min_width(ui.available_width());
            caption(ui, t("Your account"), &pal);
            ui.add_space(4.0);
            if let Some(me) = self.user.clone() {
                ui.label(RichText::new(format!("{}  ·  {}  ·  {}", me.shown_name(), me.name, if me.maintainer { t("Maintainer") } else if me.is_admin() { t("admin") } else { t("member") })).font(font(13.5)).color(pal.text));
                ui.label(RichText::new(if me.has_password { t("You sign in with a password.") } else if me.directory { t("You sign in with your directory password.") } else if me.linked { t("You sign in at your organisation.") } else { t("You have no password yet.") }).font(font(12.5)).color(pal.subtle));
                ui.add_space(6.0);
                // (Wrapped, so a narrow window shows it all rather than widen the page.)
                ui.horizontal_wrapped(|ui| {
                    // Someone who signs in through the directory or the organisation has no password of
                    // Fileflop's to change (an admin can still give one, on their page under Users).
                    let own = me.has_password || !(me.directory || me.linked);
                    if own {
                        let w = ui.available_width().min(260.0);
                        // (Changing a password asks for the one there is now.)
                        if me.has_password {
                            ui.add(egui::TextEdit::singleline(&mut self.forms.my_current).password(true).hint_text(t("Current password")).desired_width(w).font(font(13.5)).margin(Margin::symmetric(10, 6)));
                        }
                        ui.add(egui::TextEdit::singleline(&mut self.forms.my_password).password(true).hint_text(t("New password, at least 8 characters")).desired_width(w).font(font(13.5)).margin(Margin::symmetric(10, 6)));
                    }
                    if own && soft_button(ui, if me.has_password { t("Change password") } else { t("Set password") }, Some(Icon::Lock), &pal, false).clicked() {
                        let pw = std::mem::take(&mut self.forms.my_password);
                        let current = std::mem::take(&mut self.forms.my_current);
                        self.admin_op(fileflop_shared::api::AdminOp::SetPassword { id: me.id.clone(), password: pw, current }, |app, r| {
                            app.forms.my_note = Some(match r {
                                Ok(()) => (t("Your password is set.").into(), false),
                                Err(e) => (e, true),
                            });
                        });
                    }
                    if soft_button(ui, t("Sign out"), Some(Icon::Exit), &pal, false).clicked() {
                        self.actions.push(Action::SignOut);
                    }
                });
                if let Some((text, bad)) = &self.forms.my_note {
                    ui.label(RichText::new(text).font(font(12.5)).color(if *bad { pal.danger } else { pal.good }));
                }
            }
        });
    }

    /// Settings: the language the page is in, from those this Fileflop offers (plan 043).
    fn language_card(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        card(ui, &pal, |ui| {
            ui.set_min_width(ui.available_width());
            caption(ui, t("Language"), &pal);
            ui.add_space(4.0);
            self.lang_buttons(ui);
            if self.settings.lang.is_empty() {
                ui.add_space(6.0);
                small(ui, t("You haven't chosen one: you see this Fileflop's default."), &pal);
            }
        });
    }

    /// Settings: the theme, the zoom, hidden files.
    fn looks_card(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        card(ui, &pal, |ui| {
            ui.set_min_width(ui.available_width());
            caption(ui, t("Looks"), &pal);
            ui.add_space(4.0);
            self.looks(ui, true);
            ui.add_space(10.0);
            let mut hidden = self.settings.show_hidden;
            if ui.checkbox(&mut hidden, t("Show hidden files (names that start with a dot)")).changed() {
                self.settings.show_hidden = hidden;
                self.save_settings();
                self.reload();
            }
            self.order_reset_line(ui);
        });
    }

    /// Settings: which mails the person wants.
    fn mail_me_card(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let info = self.state.as_ref().map(|s| s.mail.clone()).unwrap_or_default();
        card(ui, &pal, |ui| {
            ui.set_min_width(ui.available_width());
            caption(ui, t("Mail me when"), &pal);
            ui.add_space(4.0);
            if !info.on {
                small(ui, t("Fileflop sends no mail now: an admin hasn't set it up. These choices count once it does."), &pal);
            } else if !info.has_address {
                small(ui, t("You have no e-mail address in Fileflop, so no mail is sent to you. Ask an admin to add yours."), &pal);
            } else {
                small(ui, t("Mails go to the address an admin keeps for you."), &pal);
            }
            ui.add_space(2.0);
            let mut changed = false;
            changed |= ui.checkbox(&mut self.settings.mail_shared, t("Someone shares a folder with me")).changed();
            changed |= ui.checkbox(&mut self.settings.mail_comments, t("Someone comments on my files")).changed();
            changed |= ui.checkbox(&mut self.settings.mail_ending, t("My account ends in a week")).changed();
            if changed {
                self.save_settings();
            }
        });
    }

    /// Settings: when downloads are encrypted, and the default password.
    fn encrypt_card(&mut self, ui: &mut Ui) {
        use fileflop_shared::meta::EncryptDownloads as E;
        let pal = self.pal;
        card(ui, &pal, |ui| {
            ui.set_min_width(ui.available_width());
            caption(ui, t("Encrypted downloads"), &pal);
            ui.add_space(4.0);
            small(ui, t("An encrypted download is a zip file whose files are locked with a password (AES-256)."), &pal);
            small(ui, t("Windows Explorer and the macOS Finder can't open it: use a program such as 7-Zip."), &pal);
            ui.add_space(6.0);
            ui.label(RichText::new(t("When I download")).font(font(12.5)).color(pal.subtle));
            let choices = [
                (E::Never, t("Never encrypt"), t("Choose \"Download encrypted…\" in the menu of a file or folder when you want it.")),
                (E::Ask, t("Ask me every time"), t("Each download first asks: as it is, or encrypted.")),
                (E::Zips, t("Always encrypt zip downloads"), t("Folders, and several files at once, come encrypted. A single file comes as it is.")),
                (E::All, t("Always encrypt every download"), t("Everything comes encrypted. A single file comes in a zip file of its own.")),
            ];
            ui.spacing_mut().item_spacing.y = 2.0;
            for (mode, label, _) in choices {
                if choice_row(ui, label, self.settings.encrypt == mode, &pal) && self.settings.encrypt != mode {
                    self.settings.encrypt = mode;
                    self.save_settings();
                }
            }
            ui.spacing_mut().item_spacing.y = 6.0;
            ui.add_space(2.0);
            if let Some((_, _, what)) = choices.iter().find(|c| c.0 == self.settings.encrypt) {
                small(ui, what, &pal);
            }

            ui.add_space(10.0);
            ui.label(RichText::new(t("Default password")).font(font(12.5)).color(pal.subtle));
            let set = self.settings.zip_password_set;
            if set && !self.forms.zip_password_open {
                small(ui, t("A default password is set. Encrypted downloads use it unless you type another."), &pal);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    if soft_button(ui, t("Change"), Some(Icon::Lock), &pal, false).clicked() {
                        self.forms.zip_password_open = true;
                        self.forms.zip_note = None;
                    }
                    if soft_button(ui, t("Remove"), None, &pal, true).clicked() {
                        self.set_zip_password(None);
                    }
                });
            } else {
                if !set {
                    small(ui, t("None. Then Fileflop makes a password for each encrypted download and shows it once."), &pal);
                }
                let shown = self.forms.zip_password_shown;
                let r = ui.add(egui::TextEdit::singleline(&mut self.forms.zip_password).password(!shown).hint_text(t("At least 8 characters")).desired_width(f32::INFINITY).font(font(13.5)).margin(Margin::symmetric(10, 6)));
                let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    if primary_button(ui, if set { t("Save new password") } else { t("Save password") }, Some(Icon::Lock), None).clicked() || enter {
                        let pw = self.forms.zip_password.clone();
                        if pw.chars().count() < fileflop_shared::api::ZIP_PASSWORD_MIN {
                            self.forms.zip_note = Some((t("The password needs at least 8 characters.").into(), true));
                        } else {
                            self.set_zip_password(Some(pw));
                        }
                    }
                    if soft_button(ui, if shown { t("Hide") } else { t("Show") }, Some(Icon::Eye), &pal, false).clicked() {
                        self.forms.zip_password_shown = !shown;
                    }
                    if set && soft_button(ui, t("Cancel"), None, &pal, false).clicked() {
                        self.forms.zip_password_open = false;
                        self.forms.zip_password.clear();
                        self.forms.zip_note = None;
                    }
                });
            }
            if let Some((text, bad)) = &self.forms.zip_note {
                ui.label(RichText::new(text).font(font(12.5)).color(if *bad { pal.danger } else { pal.good }));
            }
        });
    }

    /// Keeps (or with None removes) the default password on the server; the page forgets what was typed.
    fn set_zip_password(&mut self, password: Option<String>) {
        let removing = password.is_none();
        self.post("/api/prefs/zip-password", &fileflop_shared::api::ZipPasswordSet { password }, move |app, r: Result<fileflop_shared::meta::Prefs, String>| match r {
            Ok(p) => {
                app.settings.zip_password_set = p.zip_password_set;
                app.forms.zip_password.clear();
                app.forms.zip_password_shown = false;
                app.forms.zip_password_open = false;
                app.forms.zip_note = Some((if removing { t("The default password is removed.") } else { t("The default password is kept.") }.into(), false));
            }
            Err(e) => app.forms.zip_note = Some((e, true)),
        });
    }

    // ───────────────────────── looking at one file ─────────────────────────

    pub fn viewer_ui(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let Some(mut v) = self.viewer.take() else { return };
        let e = v.entry.clone();
        let (mut close, mut step, mut edit) = (false, 0, false);
        let is_md = matches!(&v.content, ViewContent::Text { md: Some(_), .. });
        let is_text = matches!(&v.content, ViewContent::Text { .. });
        // A table or a tree beside the text (plan 056, `shaped.rs`): asked for once, then a switch as Markdown's.
        if is_text {
            self.shape_ask(&e, &mut v.shaped);
        }
        let has_switch = is_md || v.shaped.ready();
        let may_edit = self.may_edit_text(&e);
        // A narrow window has the switch on a line of its own, under the bar.
        let bar = ui.available_width();
        let switch_below = has_switch && bar < 780.0;
        // (The switch in the bar takes this much of it.)
        let switch = if has_switch && !switch_below { 200.0 } else { 0.0 };
        // In a narrow window the size and date, then "3 of 9", give way to the name; the size and date also to
        // words being found.
        let finding = is_text && v.find.open;
        let (show_meta, show_count) = (bar >= if finding { 1150.0 } else { 820.0 } + switch, bar >= 600.0);
        let position = {
            let files: Vec<&Entry> = self.items.iter().filter(|x| !x.is_dir).collect();
            files.iter().position(|x| x.path == e.path).map(|i| (i + 1, files.len()))
        };

        ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), 56.0), Layout::left_to_right(Align::Center), |ui| {
            ui.add_space(12.0);
            ui.spacing_mut().item_spacing.x = 4.0;
            if icon_button(ui, Icon::Left, t("Back to the files (Esc)"), &pal, false, true).clicked() {
                close = true;
            }
            ui.add_space(6.0);
            let (icon, _) = ui.allocate_exact_size(egui::vec2(26.0, 30.0), Sense::hover());
            theme::file_art(ui.painter(), icon, e.kind, "", &pal);
            ui.add_space(4.0);
            // Finding words has a field in this line. In a narrow window the other buttons make room for it while
            // words are being found; in a very narrow one it is a button until it is asked for.
            let (tiny, narrow) = (bar < 480.0, bar < if has_switch { 900.0 } else { 700.0 });
            let find_tight = bar < 1000.0 + switch;
            let squeezed = is_text && ((narrow && v.find.open) || (tiny && v.find.wanted(ui.ctx(), "look")));
            let find_room = if !is_text {
                0.0
            } else if tiny && !squeezed {
                40.0
            } else {
                v.find.inline_width(find_tight)
            };
            let right = if squeezed {
                24.0 + find_room + if tiny || position.is_none() { 0.0 } else { 84.0 }
            } else {
220.0 + if is_text && !narrow { 250.0 } else { 0.0 } + if may_edit { 36.0 } else { 0.0 } + find_room + if is_text && !narrow { 40.0 } else { 0.0 } - if is_text && narrow { 40.0 } else { 0.0 } + if show_count { 120.0 } else { 72.0 } + if has_switch && !switch_below { 190.0 } else { 0.0 } + if show_meta { 150.0 } else { 0.0 }
            };
            let room = (ui.available_width() - right).max(60.0);
            let g = elided(ui.painter(), &e.name, font(16.0), pal.text, room);
            let (r, _) = ui.allocate_exact_size(egui::vec2(g.size().x, 30.0), Sense::hover());
            ui.painter().galley(Pos2::new(r.min.x, r.center().y - g.size().y / 2.0), g, pal.text);
            if show_meta {
                ui.add_space(8.0);
                ui.label(RichText::new(format!("{}  ·  {}", model::human_size(e.size), model::human_time(e.modified))).font(font(12.5)).color(pal.subtle));
            }

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(12.0);
                // (A text file in a narrow window: finding takes the place of opening it in a new tab.)
                // (Only what a browser shows itself: an office file would come as a page of signs.)
                if !(is_text && narrow) && self.may_tab(&e) && in_browser(&e) && icon_button(ui, Icon::Open, t("Open in a new tab"), &pal, false, true).clicked() {
                    self.actions.push(Action::OpenOutside(e.path.clone()));
                }
                if !squeezed && self.may().download && icon_button(ui, Icon::Download, t("Download"), &pal, false, true).clicked() {
                    self.actions.push(Action::SaveCopy(vec![e.path.clone()]));
                }
                if squeezed {
                } else if let Some(editor) = self.editor_for(&e) {
                    if icon_button(ui, Icon::Pencil, &tf("Edit in {editor} (opens in a new tab)", &[("editor", &editor.name)]), &pal, false, true).clicked() {
                        self.open_in_editor(&e);
                    }
                } else if may_edit && if narrow { icon_button(ui, Icon::Pencil, t("Edit"), &pal, false, true) } else { soft_button(ui, t("Edit"), Some(Icon::Pencil), &pal, false).on_hover_text(t("Edit the text here; saving goes back to the file.")) }.clicked() {
                    edit = true;
                }
                // The whole text to the clipboard. (In a narrow window the star gives way to it: that is in the list too.)
                if let ViewContent::Text { text, cut, .. } = &v.content {
                    let tip = if *cut { t("Copy the part shown") } else { t("Copy the whole text") };
                    if !squeezed && if narrow { icon_button(ui, Icon::Copy, tip, &pal, false, true) } else { soft_button(ui, t("Copy"), Some(Icon::Copy), &pal, false).on_hover_text(tip) }.clicked() {
                        ui.ctx().copy_text(text.clone());
                        self.toast(if *cut { t("Copied the part shown.") } else { t("Copied the text.") });
                    }
                }
                // How the text is shown: the whole width or a column, long lines wrapped or not.
                if is_text && !narrow && !squeezed {
                    let wide = self.settings.text_wide;
                    // (A table or a tree takes the whole width: no Wide or Narrow for it.)
                    if !v.shaped.shown(v.find.open) && soft_button(ui, if wide { t("Narrow") } else { t("Wide") }, None, &pal, false).on_hover_text(if wide { t("A column in the middle, easier to read") } else { t("The whole width of the window") }).clicked() {
                        self.settings.text_wide = !wide;
                        self.save_settings();
                    }
                    if !(is_md && !(self.md_as_text || v.find.open)) && !v.shaped.shown(v.find.open) {
                        let wraps = text_wraps(self.settings.text_wrap, &e, is_md);
                        if soft_button(ui, if wraps { t("No wrap") } else { t("Wrap") }, None, &pal, false).on_hover_text(if wraps { t("Long lines stay on one row and scroll sideways") } else { t("Long lines go on over several rows") }).clicked() {
                            self.settings.text_wrap = if wraps { 2 } else { 1 };
                            self.save_settings();
                        }
                    }
                    ui.add_space(4.0);
                }
                // Finding words: a small field here, always there.
                if let ViewContent::Text { cut, md, .. } = &v.content {
                    let hint = if *cut {
                        t("Find in the part shown")
                    } else if md.is_some() {
                        t("Find in the text")
                    } else {
                        t("Find in this file")
                    };
                    if tiny && !squeezed {
                        if icon_button(ui, Icon::Search, t("Find in this file (Ctrl+F)"), &pal, false, true).clicked() {
                            let from = v.find.from;
                            v.find.open_at(from);
                        }
                    } else {
                        v.find.inline(ui, "look", hint, &pal, find_tight);
                    }
                }
                // (A thing of a collection is starred and shared where it is.)
                let in_collection = self.shown_collection().is_some();
                // One click makes a sharing link (or takes the one there is) and copies it (`row_acts.rs`).
                if !squeezed && !in_collection && self.may_quick_share(&e) {
                    let made = self.meta.link_for(&self.rel(&e.path)).is_some_and(|l| !l.expired(model::now()));
                    if icon_button(ui, Icon::Link, if made { t("Copy its sharing link") } else { t("Make a sharing link and copy it") }, &pal, made, true).clicked() {
                        self.actions.push(Action::QuickShare(e.path.clone()));
                    }
                }
                let starred = self.starred(&e.path);
                if !squeezed && !(is_text && narrow) && !in_collection && self.may_star(&e) && icon_button(ui, if starred { Icon::StarFull } else { Icon::Star }, if starred { t("Remove the star") } else { t("Star") }, &pal, starred, true).clicked() {
                    self.actions.push(Action::Star(vec![e.path.clone()]));
                }
                ui.add_space(10.0);
                if let Some((i, n)) = position.filter(|_| !(squeezed && tiny)) {
                    // (The arrow key after the word: the arrow isn't translated, and the headings' font lacks it.)
                    if icon_button(ui, Icon::Right, &format!("{} (→)", t("Next")), &pal, false, i < n).clicked() {
                        step = 1;
                    }
                    if show_count {
                        ui.label(RichText::new(tf("{i} of {n}", &[("i", &i), ("n", &n)])).font(font(12.5)).color(pal.subtle));
                    }
                    if icon_button(ui, Icon::Left, &format!("{} (←)", t("Previous")), &pal, false, i > 1).clicked() {
                        step = -1;
                    }
                }
                if has_switch && !switch_below {
                    ui.add_space(10.0);
                    if is_md {
                        self.md_switch(ui, &mut v.find);
                    } else {
                        self.shape_switch(ui, &mut v.shaped, &mut v.find);
                    }
                }
            });
        });
        ui.painter().hline(ui.max_rect().x_range(), ui.cursor().min.y, Stroke::new(1.0, pal.border));
        if switch_below {
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.add_space(18.0);
                if is_md {
                    self.md_switch(ui, &mut v.find);
                } else {
                    self.shape_switch(ui, &mut v.shaped, &mut v.find);
                }
            });
        }

        let area = ui.available_rect_before_wrap().shrink2(egui::vec2(18.0, 14.0));
        // (A file shown in full as a PDF: a line and a button at the foot, `as_pdf.rs`.)
        let area = self.as_pdf_band(ui, &e, area);
        // (All the pages of a Keynote, Numbers or Pages file take the place of its first-page picture, also when
        // that picture comes after the PDF is ready.)
        if !matches!(v.content, ViewContent::Media(_)) {
            if let Some(url) = self.as_pdf_shown(&e) {
                v.content = crate::media::show_pdf(&url);
            }
        }
        let stage = if pal.dark { Color32::from_rgb(11, 13, 18) } else { Color32::from_rgb(236, 239, 246) };
        // (Markdown is shown as its text while finding: the formatted view has no one place for each find.)
        let as_text = self.md_as_text || v.find.open;
        // (A file that doesn't read as its table or tree: where, in one line above its text.)
        let area = crate::shaped::note_above(ui, area, &v.shaped, &pal, self.settings.text_wide);
        match &mut v.content {
            ViewContent::Loading => {
                ui.painter().rect_filled(area, CornerRadius::same(14), stage);
                ui.put(Rect::from_center_size(area.center(), egui::vec2(30.0, 30.0)), egui::Spinner::new().size(26.0).color(pal.accent));
            }
            ViewContent::Picture(tex) => {
                ui.painter().rect_filled(area, CornerRadius::same(14), stage);
                let resp = ui.interact(area, ui.scope_id().with("stage"), Sense::click_and_drag());
                let [tw, th] = tex.size();
                let fit = ((area.width() - 24.0) / tw as f32).min((area.height() - 24.0) / th as f32).min(1.0);
                if resp.hovered() {
                    let scroll = ui.input(|i| i.smooth_scroll_delta.y);
                    let pinch = ui.input(|i| i.zoom_delta());
                    let before = v.zoom;
                    v.zoom = (v.zoom * (scroll * 0.004).exp() * pinch).clamp(1.0, 12.0);
                    v.pan *= v.zoom / before;
                }
                if resp.double_clicked() {
                    v.zoom = if v.zoom > 1.01 { 1.0 } else { 2.5 };
                    v.pan = egui::Vec2::ZERO;
                }
                if resp.dragged() && v.zoom > 1.0 {
                    v.pan += resp.drag_delta();
                }
                let size = egui::vec2(tw as f32, th as f32) * fit * v.zoom;
                let slack = ((size - area.size()) / 2.0).max(egui::Vec2::ZERO);
                v.pan = v.pan.clamp(-slack, slack);
                let p = ui.painter_at(area);
                p.image(tex.id(), Rect::from_center_size(area.center() + v.pan, size), Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
                if v.zoom > 1.01 {
                    p.text(area.center_bottom() - egui::vec2(0.0, 14.0), Align2::CENTER_CENTER, format!("{:.0}%  ·  {}", v.zoom * 100.0, t("double-click to fit")), font(12.0), pal.subtle);
                }
            }
            ViewContent::Text { .. } if v.shaped.shown(v.find.open) => self.shape_show(ui, area, &mut v.shaped, &e),
            ViewContent::Text { text, cut, md: Some(blocks) } if !as_text => {
                let wide = self.settings.text_wide;
                let width = if wide { area.width() } else { area.width().min(940.0) };
                let sheet = Rect::from_center_size(area.center(), egui::vec2(width, area.height()));
                ui.painter().rect(sheet, CornerRadius::same(14), pal.card, Stroke::new(1.0, pal.border), StrokeKind::Inside);
                let mut child = ui.new_child(egui::UiBuilder::new().max_rect(sheet.shrink2(egui::vec2(6.0, 8.0))));
                let dir = e.path.parent().map(|p| p.to_path_buf()).unwrap_or_default();
                let blocks = blocks.clone();
                let cut = *cut;
                let empty = text.trim().is_empty();
                ScrollArea::vertical().id_salt("markdown").auto_shrink([false, false]).show(&mut child, |ui| {
                    let side = if width < 600.0 { 16 } else { 32 };
                    Frame::new().inner_margin(Margin::symmetric(side, 20)).show(ui, |ui| {
                        if !wide {
                            ui.set_max_width(ui.available_width().min(780.0));
                        }
                        if empty {
                            ui.add(egui::Label::new(RichText::new(t("This file is empty.")).color(pal.faint)).selectable(true));
                        }
                        let mut pictures = |src: &str| self.md_picture(&dir, src);
                        crate::markdown::show(ui, &blocks, &mut crate::markdown::Look { pal, pictures: &mut pictures, ticked: None });
                        if cut {
                            ui.add_space(14.0);
                            ui.add(egui::Label::new(RichText::new(t("… this is only the beginning of a long file.")).font(font(12.5)).color(pal.faint)).selectable(true));
                        }
                    });
                });
            }
            ViewContent::Text { text, cut, md } => {
                // (Markdown as its text is source: monospace too.)
                let code = e.kind == Kind::Code || md.is_some() || matches!(model::ext_of(&e.name).as_str(), "csv" | "tsv" | "log");
                let wide = self.settings.text_wide;
                let width = if wide { area.width() } else { area.width().min(940.0) };
                let sheet = Rect::from_center_size(area.center(), egui::vec2(width, area.height()));
                ui.painter().rect(sheet, CornerRadius::same(14), pal.card, Stroke::new(1.0, pal.border), StrokeKind::Inside);
                let mut child = ui.new_child(egui::UiBuilder::new().max_rect(sheet.shrink2(egui::vec2(6.0, 8.0))));
                let find = &mut v.find;
                ScrollArea::both().id_salt("text").auto_shrink([false, false]).show(&mut child, |ui| {
                    Frame::new().inner_margin(Margin::symmetric(20, 14)).show(ui, |ui| {
                        if text.is_empty() {
                            ui.add(egui::Label::new(RichText::new(t("This file is empty.")).color(pal.faint)).selectable(true));
                        }
                        // The text can be selected and copied, not changed. What was found is marked behind it.
                        let wrap = if !text_wraps(self.settings.text_wrap, &e, md.is_some()) {
                            f32::INFINITY
                        } else {
                            ui.set_max_width(width - 70.0);
                            ui.available_width()
                        };
                        let text_font = if code { mono(13.0) } else { font(14.5) };
                        let behind = ui.painter().add(egui::Shape::Noop);
                        let mut shown: &str = text.as_str();
                        let mut layouter = |ui: &Ui, buf: &dyn egui::TextBuffer, _: f32| ui.painter().layout(buf.as_str().to_string(), text_font.clone(), pal.text, wrap);
                        let out = egui::TextEdit::multiline(&mut shown)
                            .id(egui::Id::unique("viewer-text"))
                            .frame(Frame::NONE)
                            .margin(Margin::ZERO)
                            .desired_width(if wrap.is_finite() { wrap } else { f32::INFINITY })
                            .desired_rows(1)
                            .layouter(&mut layouter)
                            .show(ui);
                        if find.open {
                            // (The text doesn't change while it is looked at: its length tells it.)
                            find.refresh(text, text.len() as u64);
                            ui.painter().set(behind, egui::Shape::Vec(find.marks(&out.galley, out.galley_pos, ui.clip_rect(), &pal)));
                            if find.go {
                                find.go = false;
                                if let Some(p) = find.place(&out.galley, out.galley_pos) {
                                    ui.scroll_to_rect(p.expand2(egui::vec2(40.0, 0.0)), Some(Align::Center));
                                }
                            }
                        }
                        if *cut {
                            ui.add_space(10.0);
                            ui.add(egui::Label::new(RichText::new(t("… this is only the beginning of a long file.")).font(font(12.5)).color(pal.faint)).selectable(true));
                        }
                    });
                });
            }
            ViewContent::Model { mesh, texture, yaw, pitch, drawn } => {
                ui.painter().rect_filled(area, CornerRadius::same(14), stage);
                let resp = ui.interact(area, ui.scope_id().with("stage"), Sense::click_and_drag());
                if resp.dragged() {
                    *yaw += resp.drag_delta().x * 0.01;
                    *pitch = (*pitch + resp.drag_delta().y * 0.01).clamp(-1.5, 1.5);
                }
                if resp.double_clicked() {
                    *yaw = 0.0;
                    *pitch = 0.0;
                }
                let side = area.width().min(area.height()) - 20.0;
                // Coarser while it's being turned, so it follows the hand.
                let px = if resp.dragged() { 300 } else { ((side * ui.ctx().pixels_per_point()) as usize).clamp(200, 900) };
                if *drawn != Some((*yaw, *pitch, px)) {
                    let img = crate::stl::render(mesh, px, *yaw, *pitch);
                    *texture = Some(ui.ctx().load_texture("model", egui::ColorImage::from_rgba_unmultiplied([px, px], &img), egui::TextureOptions::LINEAR));
                    *drawn = Some((*yaw, *pitch, px));
                    if resp.dragged() {
                        ui.ctx().request_repaint();
                    }
                }
                if !resp.dragged() && drawn.map(|d| d.2 == 300).unwrap_or(false) {
                    ui.ctx().request_repaint();
                }
                if let Some(tex) = texture {
                    ui.painter().image(tex.id(), Rect::from_center_size(area.center(), egui::vec2(side, side)), Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
                }
                ui.painter().text(area.center_bottom() - egui::vec2(0.0, 16.0), Align2::CENTER_CENTER, tn(mesh.tris.len(), "Drag to turn it  ·  1 triangle", "Drag to turn it  ·  {n} triangles"), font(12.5), pal.subtle);
                resp.on_hover_cursor(egui::CursorIcon::Grab);
            }
            ViewContent::Zip(list) => {
                let width = area.width().min(760.0);
                let sheet = Rect::from_center_size(area.center(), egui::vec2(width, area.height()));
                ui.painter().rect(sheet, CornerRadius::same(14), pal.card, Stroke::new(1.0, pal.border), StrokeKind::Inside);
                let mut child = ui.new_child(egui::UiBuilder::new().max_rect(sheet.shrink(16.0)));
                let ui = &mut child;
                ui.horizontal(|ui| {
                    let files = list.iter().filter(|x| !x.2).count();
                    let total: u64 = list.iter().map(|x| x.1).sum();
                    ui.label(RichText::new(tnf(files, "1 file inside  ·  {size} unpacked", "{n} files inside  ·  {size} unpacked", &[("size", &model::human_size(total))])).font(font(14.0)).color(pal.text));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        // (A tar file, or one file packed with gzip, bzip2 or xz: "Unpack here", plan 056.)
                        let label = if model::ext_of(&e.name) == "zip" { t("Unzip here") } else { t("Unpack here") };
                        if fileflop_shared::archive::listed(&e.name) && primary_button(ui, label, Some(Icon::Folder), None).clicked() {
                            self.actions.push(Action::Unzip(e.path.clone()));
                            close = true;
                        }
                    });
                });
                ui.add_space(8.0);
                ui.spacing_mut().item_spacing.y = 0.0;
                // The names can be selected and copied, one on each line (plan 053).
                let short = |name: &str| name.trim_end_matches('/').rsplit('/').next().unwrap_or(name).to_string();
                let mut sheet = crate::select::Sheet::begin(ui, egui::Id::unique("zip-selection"), pal);
                ScrollArea::vertical().id_salt("zip").auto_shrink([false, false]).show_rows(ui, 30.0, list.len(), |ui, range| {
                    for i in range {
                        let (name, size, is_dir) = &list[i];
                        let (row, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 30.0), Sense::hover());
                        let depth = name.trim_end_matches('/').matches('/').count() as f32;
                        let short = name.trim_end_matches('/').rsplit('/').next().unwrap_or(name);
                        let x = row.min.x + 6.0 + depth * 16.0;
                        icons::draw(ui.painter(), Rect::from_min_size(Pos2::new(x, row.center().y - 8.0), egui::vec2(16.0, 16.0)), if *is_dir { Icon::Folder } else { Icon::File }, if *is_dir { theme::kind_color(Kind::Folder) } else { pal.subtle });
                        let g = elided(ui.painter(), short, font(13.5), pal.text, row.max.x - x - 120.0);
                        sheet.piece(ui, i, Pos2::new(x + 24.0, row.center().y - g.size().y / 2.0), g, pal.text);
                        if !*is_dir {
                            ui.painter().text(Pos2::new(row.max.x - 8.0, row.center().y), Align2::RIGHT_CENTER, model::human_size(*size), font(12.5), pal.subtle);
                        }
                    }
                    sheet.end(ui, list.len().checked_sub(1), |a, b| {
                        let names: Vec<String> = list.iter().map(|x| short(&x.0)).collect();
                        crate::select::copy_text(a, b, |k| names.get(k).map(|n| crate::select::Bit { sep: "\n", lead: "", text: n }))
                    });
                });
            }
            ViewContent::Media(p) => self.media_ui(ui, &e, p, area),
            ViewContent::InTab(message) | ViewContent::Nothing(message) => {
                ui.painter().rect_filled(area, CornerRadius::same(14), stage);
                let c = area.center() - egui::vec2(0.0, 50.0);
                theme::file_art(ui.painter(), Rect::from_center_size(c, egui::vec2(110.0, 110.0)), e.kind, &model::ext_of(&e.name), &pal);
                // (The words can be selected and copied: an error to pass on, say.)
                let g = ui.painter().layout(message.clone(), font(14.5), pal.subtle, area.width() - 40.0);
                crate::select::one(ui, egui::Id::unique("viewer-message"), c + egui::vec2(0.0, 84.0) - g.size() / 2.0, g, pal.subtle, message, pal);
                // The browser shows it in a tab of its own; what it can't show is downloaded instead.
                let button = Rect::from_center_size(c + egui::vec2(0.0, 130.0), egui::vec2(250.0, 36.0));
                let mut child = ui.new_child(egui::UiBuilder::new().max_rect(button));
                // What can be done instead, by the table of endings (plan 042): the browser shows it, or its
                // editor does, or it can be downloaded.
                if self.may_tab(&e) && in_browser(&e) {
                    if primary_button(&mut child, t("Open in a new tab"), Some(Icon::Open), Some(250.0)).clicked() {
                        self.actions.push(Action::OpenOutside(e.path.clone()));
                    }
                } else if let Some(editor) = self.editor_for(&e) {
                    if primary_button(&mut child, &tf("Look at it in {editor}", &[("editor", &editor.name)]), Some(Icon::Eye), Some(250.0)).on_hover_text(t("Opens in a new tab; nothing is saved until you choose Edit there.")).clicked() {
                        self.look_in_editor(&e);
                    }
                } else if self.may().download {
                    if primary_button(&mut child, t("Download"), Some(Icon::Download), Some(250.0)).clicked() {
                        self.actions.push(Action::SaveCopy(vec![e.path.clone()]));
                    }
                } else {
                    child.vertical_centered(|ui| ui.label(RichText::new(t("You may not download files. Ask an admin.")).font(font(12.5)).color(pal.faint)));
                }
            }
        }

        if !close && self.viewer.is_none() {
            self.viewer = Some(v);
        }
        if step != 0 {
            self.viewer_step(step);
        }
        if edit {
            self.open_text_editor(&e);
        }
    }

    /// "Formatted | Text" for a Markdown file. (Finding words shows the text: back to Formatted ends it.)
    fn md_switch(&mut self, ui: &mut Ui, find: &mut Find) {
        let pal = self.pal;
        let current = if self.md_as_text || find.open { "text" } else { "formatted" };
        if let Some(c) = segmented_line(ui, &[("formatted", t("Formatted")), ("text", t("Text"))], current, &pal) {
            self.md_as_text = c == "text";
            if !self.md_as_text {
                find.close();
            }
        }
    }

    /// The keys of finding in a text file looked at (Ctrl+F, Esc, Enter, F3). True when one was used.
    pub fn viewer_find_keys(&mut self, ctx: &egui::Context) -> bool {
        let Some(v) = self.viewer.as_mut() else { return false };
        if !matches!(v.content, ViewContent::Text { .. }) {
            return false;
        }
        v.find.keys(ctx, "look") != KeyDid::Nothing
    }

    // ───────────────────────── dialogs ─────────────────────────

    pub fn dialogs(&mut self, ctx: &egui::Context) {
        let pal = self.pal;
        let Some(mut d) = self.dialog.take() else {
            self.dialog_shown = false;
            return;
        };
        let fresh = !self.dialog_shown;
        self.dialog_shown = true;
        let mut keep = true;
        let enter = ctx.input(|i| i.key_pressed(egui::Key::Enter));
        let escape = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        let frame = Frame::new().fill(pal.raised).stroke(Stroke::new(1.0, pal.border)).corner_radius(CornerRadius::same(16)).inner_margin(Margin::same(22));
        // egui keeps the size a dialog had and lays the next one out within it. A dialog that is new (or
        // takes another's place) is measured afresh, so it is never as tall as one shown before it.
        let kind = egui::Id::unique(std::mem::discriminant(&d));
        let first = fresh || ctx.memory(|m| m.data.get_temp::<egui::Id>(egui::Id::unique("dialog-kind"))) != Some(kind);
        ctx.memory_mut(|m| m.data.insert_temp(egui::Id::unique("dialog-kind"), kind));
        let id = egui::Id::unique("dialog");
        let modal = egui::Modal::new(id).area(egui::Modal::default_area(id).sizing_pass(first)).frame(frame).backdrop_color(Color32::from_black_alpha(if pal.dark { 150 } else { 90 })).show(ctx, |ui| {
            // (In a narrow window the dialog narrows too: 22 of margin on each side, and some room around.)
            ui.set_width(430.0f32.min(ctx.content_rect().width() - 2.0 * 22.0 - 24.0).max(200.0));
            ui.spacing_mut().item_spacing.y = 6.0;
            let title = |ui: &mut Ui, text: &str| {
                ui.label(RichText::new(text).font(display(18.0)).color(pal.text));
                ui.add_space(2.0);
            };
            let body = |ui: &mut Ui, text: &str| {
                ui.add(egui::Label::new(RichText::new(text).font(font(13.5)).color(pal.subtle)).wrap());
            };
            let name_box = |ui: &mut Ui, name: &mut String| {
                let r = ui.add(egui::TextEdit::singleline(name).desired_width(f32::INFINITY).font(font(14.5)).margin(Margin::symmetric(10, 8)));
                if fresh {
                    r.request_focus();
                }
            };
            // Cancel on the left of the main button; returns (main pressed, cancel pressed).
            let buttons = |ui: &mut Ui, main: &str, danger: bool| -> (bool, bool) {
                let mut out = (false, false);
                ui.add_space(12.0);
                button_row(ui, |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    out.0 = if danger { soft_button(ui, main, None, &pal, true).clicked() } else { primary_button(ui, main, None, None).clicked() };
                    out.1 = soft_button(ui, t("Cancel"), None, &pal, false).clicked();
                });
                out
            };
            let problem = |ui: &mut Ui, result: Result<(), String>| -> bool {
                match result {
                    Ok(()) => false,
                    Err(e) => {
                        ui.memory_mut(|m| m.data.insert_temp(egui::Id::unique("dialog-error"), e));
                        true
                    }
                }
            };
            let error: Option<String> = ui.memory(|m| m.data.get_temp(egui::Id::unique("dialog-error")));
            let show_error = |ui: &mut Ui| {
                if let Some(e) = &error {
                    ui.label(RichText::new(e).font(font(12.5)).color(pal.danger));
                }
            };

            match &mut d {
                Dialog::Welcome { samples, name, password, error } => {
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(egui::vec2(56.0, 56.0), Sense::hover());
                        egui::Image::new(&self.logo).paint_at(ui, r);
                        ui.add_space(6.0);
                        ui.vertical(|ui| {
                            ui.add_space(4.0);
                            ui.label(RichText::new(t("Welcome to Fileflop")).font(display(20.0)).color(pal.text));
                            ui.label(RichText::new(t("Your files, tidy and close at hand.")).font(font(13.5)).color(pal.subtle));
                        });
                    });
                    ui.add_space(10.0);
                    body(ui, t("Nobody has an account here yet. You are the first person, and the admin: you can add other people later in the control panel."));
                    ui.add_space(4.0);
                    ui.columns(2, |cols| {
                        cols[0].label(RichText::new(t("Your name to sign in with")).font(font(12.5)).color(pal.subtle));
                        let r = cols[0].add(egui::TextEdit::singleline(name).hint_text("admin").desired_width(f32::INFINITY).font(font(14.0)).margin(Margin::symmetric(10, 7)));
                        if fresh {
                            r.request_focus();
                        }
                        cols[1].label(RichText::new(t("Password")).font(font(12.5)).color(pal.subtle));
                        cols[1].add(egui::TextEdit::singleline(password).password(true).hint_text(t("At least 8 characters")).desired_width(f32::INFINITY).font(font(14.0)).margin(Margin::symmetric(10, 7)));
                    });
                    ui.add_space(4.0);
                    ui.checkbox(samples, t("Add a few sample files to my folder"));
                    if let Some(e) = error {
                        ui.label(RichText::new(e.as_str()).font(font(12.5)).color(pal.danger));
                    }
                    ui.add_space(12.0);
                    button_row(ui, |ui| {
                        if self.busy > 0 {
                            ui.spinner();
                        } else if primary_button(ui, t("Start"), None, Some(120.0)).clicked() || enter {
                            if let Err(e) = self.first_user(&name.clone(), &password.clone(), *samples) {
                                *error = Some(e);
                            }
                        }
                    });
                }
                Dialog::Collection(ask) => keep = self.collection_dialog(ui, ask, fresh, enter),
                Dialog::PadShare(ask) => keep = self.pad_share_dialog(ui, ask),
                Dialog::NewFolder { name } => {
                    title(ui, t("New folder"));
                    name_box(ui, name);
                    show_error(ui);
                    let (ok, cancel) = buttons(ui, t("Make folder"), false);
                    if ok || enter {
                        keep = problem(ui, self.do_new_folder(name));
                    }
                    keep &= !cancel;
                }
                Dialog::NewFolderWith { name, paths } => {
                    title(ui, t("New folder with the selection"));
                    let n = paths.len();
                    body(ui, &tn(n, "A new folder is made here and the selected one is moved into it.", "A new folder is made here and the {n} selected are moved into it."));
                    name_box(ui, name);
                    show_error(ui);
                    let (ok, cancel) = buttons(ui, t("Make folder"), false);
                    if ok || enter {
                        keep = problem(ui, self.do_new_folder_with(name, paths));
                    }
                    keep &= !cancel;
                }
                Dialog::NewFile { name } => {
                    title(ui, t("New file"));
                    body(ui, t("An empty text file in this folder. Open it to write in it."));
                    name_box(ui, name);
                    show_error(ui);
                    let (ok, cancel) = buttons(ui, t("Make file"), false);
                    if ok || enter {
                        keep = problem(ui, self.do_new_file(name));
                    }
                    keep &= !cancel;
                }
                Dialog::PadToFile { name } => {
                    title(ui, t("Save a copy in your files"));
                    let dir = self.current_dir();
                    let folder = if dir == self.home { self.root_name() } else { dir.file_name().unwrap_or_default().to_string_lossy().to_string() };
                    body(ui, &tf("The pad's text goes into \"{folder}\" as a file. The pad stays as it is. A name that is taken isn't overwritten.", &[("folder", &folder)]));
                    name_box(ui, name);
                    show_error(ui);
                    let (ok, cancel) = buttons(ui, t("Save a copy"), false);
                    if ok || enter {
                        keep = problem(ui, self.check_writable().and_then(|_| self.do_pad_to_file(name)));
                    }
                    keep &= !cancel;
                }
                Dialog::PadRemove { pad, title: name } => {
                    title(ui, t("Remove this pad?"));
                    body(ui, &tf("\"{name}\" and its history leave your list. They stay under \"Removed pads\" for 30 days and can be brought back from there.", &[("name", &name)]));
                    let (ok, cancel) = buttons(ui, t("Remove the pad"), true);
                    if ok {
                        self.pad_remove(&pad.clone());
                        keep = false;
                    }
                    keep &= !cancel;
                }
                Dialog::Rename { path, name } => {
                    title(ui, t("Rename"));
                    name_box(ui, name);
                    show_error(ui);
                    let (ok, cancel) = buttons(ui, t("Rename"), false);
                    if ok || enter {
                        let path = path.clone();
                        keep = problem(ui, self.do_rename(&path, name));
                    }
                    keep &= !cancel;
                }
                Dialog::Encrypt { paths, ask, encrypt, pick, typed, shown } => {
                    let (n, first) = (paths.len(), paths.first().map(|p| p.file_name().unwrap_or_default().to_string_lossy().to_string()).unwrap_or_default());
                    let has_default = self.settings.zip_password_set;
                    if *ask {
                        title(ui, t("Download"));
                        body(ui, &tnf(n, "Download \"{name}\" as it is, or encrypted?", "Download {n} items as it is, or encrypted?", &[("name", &first)]));
                        ui.add_space(2.0);
                        if let Some(p) = segmented(ui, &[("plain", t("As it is")), ("encrypted", t("Encrypted"))], if *encrypt { "encrypted" } else { "plain" }, &pal) {
                            *encrypt = p == "encrypted";
                        }
                    } else {
                        title(ui, t("Download encrypted"));
                    }
                    if *encrypt {
                        if !*ask {
                            body(ui, &tnf(n, "\"{name}\" comes as a zip file whose files are locked with a password (AES-256).", "{n} items come as a zip file whose files are locked with a password (AES-256).", &[("name", &first)]));
                        }
                        ui.add_space(4.0);
                        ui.label(RichText::new(t("Password")).font(font(12.5)).color(pal.subtle));
                        ui.spacing_mut().item_spacing.y = 2.0;
                        if has_default && choice_row(ui, t("My default password"), *pick == PasswordPick::Mine, &pal) {
                            *pick = PasswordPick::Mine;
                        }
                        if choice_row(ui, t("Type one for this download"), *pick == PasswordPick::Typed, &pal) {
                            *pick = PasswordPick::Typed;
                        }
                        if choice_row(ui, t("Let Fileflop make one"), *pick == PasswordPick::Made, &pal) {
                            *pick = PasswordPick::Made;
                        }
                        ui.spacing_mut().item_spacing.y = 6.0;
                        if *pick == PasswordPick::Typed {
                            ui.horizontal(|ui| {
                                let w = ui.available_width() - 80.0;
                                let r = ui.add(egui::TextEdit::singleline(typed).password(!*shown).hint_text(t("At least 8 characters")).desired_width(w).font(font(14.0)).margin(Margin::symmetric(10, 7)));
                                if fresh || ui.memory(|m| m.focused().is_none()) && typed.is_empty() {
                                    r.request_focus();
                                }
                                if soft_button(ui, if *shown { t("Hide") } else { t("Show") }, None, &pal, false).clicked() {
                                    *shown = !*shown;
                                }
                            });
                        }
                        if *pick == PasswordPick::Made {
                            small(ui, t("You see it once, as the download starts."), &pal);
                        }
                        ui.add_space(2.0);
                        small(ui, t("Windows Explorer and the macOS Finder can't open it: use a program such as 7-Zip."), &pal);
                    }
                    show_error(ui);
                    let (ok, cancel) = buttons(ui, t("Download"), false);
                    if ok || enter {
                        if !*encrypt {
                            self.plain_download(paths);
                            keep = false;
                        } else {
                            let password = match pick {
                                PasswordPick::Mine => Ok(fileflop_shared::api::ZipPassword::Mine),
                                PasswordPick::Made => Ok(fileflop_shared::api::ZipPassword::Generate),
                                PasswordPick::Typed if typed.chars().count() < fileflop_shared::api::ZIP_PASSWORD_MIN => Err(t("The password needs at least 8 characters.").to_string()),
                                PasswordPick::Typed => Ok(fileflop_shared::api::ZipPassword::Typed(std::mem::take(typed))),
                            };
                            match password {
                                Ok(pw) => {
                                    self.ticket_download(paths.clone(), Some(true), pw);
                                    keep = false;
                                }
                                Err(e) => {
                                    problem(ui, Err(e));
                                }
                            }
                        }
                    }
                    keep &= !cancel;
                }
                Dialog::MadePassword { password, name } => {
                    title(ui, t("The password of your download"));
                    body(ui, &tf("\"{name}\" is locked with this password, made for it alone. Copy it now: it won't be shown again.", &[("name", &name)]));
                    ui.add_space(4.0);
                    Frame::new().fill(pal.card).stroke(Stroke::new(1.0, pal.accent)).corner_radius(CornerRadius::same(10)).inner_margin(Margin::symmetric(12, 10)).show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.add(egui::Label::new(RichText::new(password.as_str()).font(mono(15.0)).color(pal.accent)).wrap());
                    });
                    ui.add_space(4.0);
                    small(ui, t("Windows Explorer and the macOS Finder can't open it: use a program such as 7-Zip."), &pal);
                    ui.add_space(12.0);
                    button_row(ui, |ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        if primary_button(ui, t("Copy"), Some(Icon::Copy), None).clicked() {
                            ui.ctx().copy_text(password.clone());
                            self.toast(t("Password copied"));
                        }
                        if soft_button(ui, t("Done"), None, &pal, false).clicked() {
                            keep = false;
                        }
                    });
                }
                Dialog::ZipName { paths, name } => {
                    title(ui, t("Make a zip file"));
                    body(ui, &tn(paths.len(), "Packs 1 item into one file, next to it.", "Packs {n} items into one file, next to them."));
                    name_box(ui, name);
                    show_error(ui);
                    let (ok, cancel) = buttons(ui, t("Zip"), false);
                    if ok || enter {
                        keep = problem(ui, self.do_zip(paths.clone(), name));
                    }
                    keep &= !cancel;
                }
                Dialog::ZipPassword { path, typed, shown, wrong } => {
                    title(ui, t("This zip file is protected"));
                    body(ui, &tf("Type the password of \"{name}\" to unzip it.", &[("name", &path.file_name().unwrap_or_default().to_string_lossy())]));
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        let w = ui.available_width() - 80.0;
                        let r = ui.add(egui::TextEdit::singleline(typed).password(!*shown).hint_text(t("Password")).desired_width(w).font(font(14.0)).margin(Margin::symmetric(10, 7)));
                        if fresh || ui.memory(|m| m.focused().is_none()) && typed.is_empty() {
                            r.request_focus();
                        }
                        if soft_button(ui, if *shown { t("Hide") } else { t("Show") }, None, &pal, false).clicked() {
                            *shown = !*shown;
                        }
                    });
                    if *wrong {
                        ui.label(RichText::new(t("That password doesn't open this zip file. Try again.")).font(font(12.5)).color(pal.danger));
                    }
                    let (ok, cancel) = buttons(ui, t("Unzip"), false);
                    if (ok || enter) && !typed.is_empty() {
                        // (What was typed leaves the page with the request and is not kept.)
                        self.unzip_with_password(path.clone(), std::mem::take(typed));
                        keep = false;
                    }
                    keep &= !cancel;
                }
                Dialog::Delete { paths } => {
                    let (n, first) = (paths.len(), paths.first().map(|p| p.file_name().unwrap_or_default().to_string_lossy().to_string()).unwrap_or_default());
                    title(ui, t("Move to the trash?"));
                    match self.shared_by() {
                        Some(owner) => body(ui, &tnf(n, "\"{name}\" will wait in {owner}'s trash. Only {owner} can put it back.", "{n} items will wait in {owner}'s trash. Only {owner} can put it back.", &[("name", &first), ("owner", &owner)])),
                        None => body(ui, &tnf(n, "\"{name}\" will wait in the trash, from where you can put it back.", "{n} items will wait in the trash, from where you can put it back.", &[("name", &first)])),
                    }
                    // (Moving to the trash stays what Enter does; deleting for good is the quiet choice on
                    // the left, and asks once more.)
                    let offer = self.may_delete_for_good();
                    let (mut ok, mut cancel, mut for_good) = (false, false, false);
                    ui.add_space(12.0);
                    button_row(ui, |ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        ok = soft_button(ui, t("Move to the trash"), None, &pal, true).clicked();
                        cancel = soft_button(ui, t("Cancel"), None, &pal, false).clicked();
                        if offer {
                            ui.with_layout(Layout::left_to_right(Align::Center), |ui| for_good = quiet_link(ui, t("Delete for good…"), pal.danger).clicked());
                        }
                    });
                    if ok || enter {
                        self.do_delete(paths.clone());
                        keep = false;
                    } else if for_good {
                        self.dialog = Some(Dialog::DeleteForGood { paths: paths.clone() });
                        keep = false;
                    }
                    keep &= !cancel;
                }
                Dialog::DeleteForGood { paths } => {
                    let (n, first) = (paths.len(), paths.first().map(|p| p.file_name().unwrap_or_default().to_string_lossy().to_string()).unwrap_or_default());
                    title(ui, t("Delete for good?"));
                    body(ui, &tnf(n, "\"{name}\" will be gone. This can't be undone.", "{n} items will be gone. This can't be undone.", &[("name", &first)]));
                    // (Only the button does it: never Enter.)
                    let (ok, cancel) = buttons(ui, t("Delete for good"), true);
                    if ok {
                        self.do_delete_for_good(paths.clone());
                        keep = false;
                    }
                    keep &= !cancel;
                }
                Dialog::EmptyTrash => {
                    title(ui, t("Empty the trash?"));
                    body(ui, &tn(self.meta.trash.len(), "1 item will be deleted for good. This can't be undone.", "{n} items will be deleted for good. This can't be undone."));
                    let (ok, cancel) = buttons(ui, t("Delete for good"), true);
                    if ok {
                        self.empty_trash();
                        keep = false;
                    }
                    keep &= !cancel;
                }
                Dialog::Purge { id, name } => {
                    title(ui, t("Delete for good?"));
                    body(ui, &tf("\"{name}\" will be gone. This can't be undone.", &[("name", &name)]));
                    let (ok, cancel) = buttons(ui, t("Delete for good"), true);
                    if ok {
                        self.purge(id);
                        keep = false;
                    }
                    keep &= !cancel;
                }
                Dialog::Target { paths, copy, target } => {
                    title(ui, if *copy { t("Copy to…") } else { t("Move to…") });
                    body(ui, &tn(paths.len(), "Choose the folder for 1 item.", "Choose the folder for {n} items."));
                    ui.add_space(2.0);
                    let folders = self.target_folders(paths, *copy);
                    Frame::new().fill(pal.card).stroke(Stroke::new(1.0, pal.border)).corner_radius(CornerRadius::same(10)).inner_margin(Margin::same(6)).show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 1.0;
                        ScrollArea::vertical().max_height(260.0).auto_shrink([false, false]).show_rows(ui, 30.0, folders.len(), |ui, range| {
                            for i in range {
                                let f = &folders[i];
                                let rel = model::rel(&self.home, f);
                                let depth = if rel.is_empty() { 0 } else { rel.matches('/').count() + 1 };
                                let label = if rel.is_empty() { self.root_name() } else { f.file_name().unwrap_or_default().to_string_lossy().to_string() };
                                let (row, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 30.0), Sense::click());
                                let on = f == target;
                                if on {
                                    ui.painter().rect_filled(row, CornerRadius::same(7), pal.accent_soft);
                                } else if resp.hovered() {
                                    ui.painter().rect_filled(row, CornerRadius::same(7), pal.hover);
                                }
                                let x = row.min.x + 8.0 + depth as f32 * 16.0;
                                icons::draw(ui.painter(), Rect::from_min_size(Pos2::new(x, row.center().y - 8.0), egui::vec2(16.0, 16.0)), if rel.is_empty() { Icon::Home } else { Icon::Folder }, if on { pal.accent } else { theme::kind_color(Kind::Folder) });
                                let g = elided(ui.painter(), &label, font(13.5), pal.text, row.max.x - x - 34.0);
                                ui.painter().galley(Pos2::new(x + 24.0, row.center().y - g.size().y / 2.0), g, pal.text);
                                if resp.clicked() {
                                    *target = f.clone();
                                }
                            }
                        });
                    });
                    let (ok, cancel) = buttons(ui, if *copy { t("Copy here") } else { t("Move here") }, false);
                    if ok {
                        self.do_target(paths.clone(), *copy, target.clone());
                        keep = false;
                    }
                    keep &= !cancel;
                }
                Dialog::RemoteNewFolder { name } => {
                    title(ui, t("New folder on the server"));
                    name_box(ui, name);
                    show_error(ui);
                    let (ok, cancel) = buttons(ui, t("Make folder"), false);
                    if ok || enter {
                        keep = problem(ui, self.remote_new_folder(name));
                    }
                    keep &= !cancel;
                }
                Dialog::RemoteRename { from, name } => {
                    title(ui, t("Rename on the server"));
                    name_box(ui, name);
                    show_error(ui);
                    let (ok, cancel) = buttons(ui, t("Rename"), false);
                    if ok || enter {
                        keep = problem(ui, self.remote_rename(from, name));
                    }
                    keep &= !cancel;
                }
                Dialog::RemoteDelete { name, is_dir } => {
                    let kind = self.remote.as_ref().map(|r| r.mount.kind).unwrap_or(fileflop_shared::api::MountKind::Ftp);
                    use crate::admin::pick;
                    title(ui, pick(kind, t("Remove from the bucket?"), t("Remove from the share?"), t("Remove from the server?")));
                    let holes: [(&str, &dyn std::fmt::Display); 1] = [("name", name)];
                    body(ui, &if *is_dir {
                        pick(kind, tf("The folder \"{name}\" will be removed from the bucket, if it is empty. This can't be undone.", &holes), tf("The folder \"{name}\" will be removed from the share, if it is empty. This can't be undone.", &holes), tf("The folder \"{name}\" will be removed from the server, if it is empty. This can't be undone.", &holes))
                    } else {
                        pick(kind, tf("\"{name}\" will be deleted in the bucket. There is no trash there, so this can't be undone.", &holes), tf("\"{name}\" will be deleted in the share. There is no trash there, so this can't be undone.", &holes), tf("\"{name}\" will be deleted on the server. There is no trash there, so this can't be undone.", &holes))
                    });
                    let (ok, cancel) = buttons(ui, t("Remove"), true);
                    if ok {
                        self.remote_delete(name, *is_dir);
                        keep = false;
                    }
                    keep &= !cancel;
                }
                Dialog::RemoveUser { id, name } => {
                    title(ui, t("Delete this account?"));
                    body(ui, &tf("{name} can't sign in any more. Their files stay in their folder on the server; nothing is deleted.", &[("name", &name)]));
                    let (ok, cancel) = buttons(ui, t("Delete"), true);
                    if ok {
                        self.admin_op(fileflop_shared::api::AdminOp::RemoveUser { id: id.clone() }, |app, r| {
                            if let Err(e) = r {
                                app.oops(e);
                            }
                        });
                        keep = false;
                    }
                    keep &= !cancel;
                }
                Dialog::RemoveGroup { id, name } => {
                    title(ui, t("Delete this group?"));
                    body(ui, &tf("The people in \"{name}\" lose the shared sections and folders given to the group; a shared section only for groups stays closed to everyone else. No files are deleted.", &[("name", &name)]));
                    let (ok, cancel) = buttons(ui, t("Delete group"), true);
                    if ok {
                        self.remove_group(id.clone());
                        keep = false;
                    }
                    keep &= !cancel;
                }
                Dialog::RemoveFieldSet { id, name } => {
                    title(ui, t("Delete this field set?"));
                    body(ui, &tf("\"{name}\" and its values go from every file, hidden fields too. This can't be undone.", &[("name", &name)]));
                    let (ok, cancel) = buttons(ui, t("Delete it and its values"), true);
                    if ok {
                        self.remove_field_set(id.clone());
                        keep = false;
                    }
                    keep &= !cancel;
                }
                Dialog::StartForEveryone => {
                    title(ui, t("Use these defaults for everyone now?"));
                    body(ui, t("What people chose for the details panel, list or tiles, sorting, columns, hidden files and the sidebar is replaced, yours too. They can change it again. This can't be undone."));
                    let (ok, cancel) = buttons(ui, t("Use for everyone"), true);
                    if ok {
                        let start = self.server_settings().start;
                        self.set_start(start, true);
                        keep = false;
                    }
                    keep &= !cancel;
                }
                Dialog::RemovePlace { id, name, section } => {
                    title(ui, if *section { t("Remove this shared section?") } else { t("Remove external storage?") });
                    body(ui, &tf("\"{name}\" leaves the sidebar for everyone who saw it. Its files are kept.", &[("name", &name)]));
                    let (ok, cancel) = buttons(ui, t("Remove"), true);
                    if ok {
                        let (id, section) = (id.clone(), *section);
                        self.remove_place(&id, section);
                        keep = false;
                    }
                    keep &= !cancel;
                }
                Dialog::Share { rel, days } => {
                    let name = std::path::Path::new(rel.as_str()).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                    let existing = self.meta.link_for(rel).cloned();
                    title(ui, t("Sharing link"));
                    // (The server's number of days is one of the choices too, when it is another.)
                    let own = self.link_days().filter(|d| ![1, 7, 30].contains(d)).map(|d| (d.to_string(), tn(d, "1 day", "{n} days")));
                    let mut choices: Vec<(&str, &str)> = vec![("1", t("1 day")), ("7", t("7 days")), ("30", t("30 days"))];
                    if let Some((key, label)) = &own {
                        choices.push((key.as_str(), label.as_str()));
                    }
                    choices.push(("0", t("Never")));
                    let current = days.map(|d| d.to_string()).unwrap_or_else(|| "0".into());
                    match existing {
                        Some(link) => {
                            let address = self.link_address(&link.token);
                            body(ui, &tf("Whoever has this link can download \"{name}\", without signing in.", &[("name", &name)]));
                            ui.add_space(4.0);
                            Frame::new().fill(pal.card).stroke(Stroke::new(1.0, pal.border)).corner_radius(CornerRadius::same(10)).inner_margin(Margin::symmetric(12, 10)).show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                ui.add(egui::Label::new(RichText::new(&address).font(mono(12.5)).color(pal.accent)).wrap());
                            });
                            ui.add_space(4.0);
                            let ends = match link.expires {
                                Some(at) if link.expired(model::now()) => tf("Ended {when}", &[("when", &model::human_time(at))]),
                                Some(at) => tf("Ends {when}", &[("when", &model::human_time(at))]),
                                None => t("Never ends").to_string(),
                            };
                            ui.label(RichText::new(format!("{ends}  ·  {}", tn(link.downloads, "1 download so far", "{n} downloads so far"))).font(font(12.5)).color(pal.subtle));
                            ui.add_space(6.0);
                            ui.label(RichText::new(t("Let it end after")).font(font(12.5)).color(pal.faint));
                            if let Some(pick) = segmented(ui, &choices, "", &pal) {
                                let n: u64 = pick.parse().unwrap_or(0);
                                *days = if n == 0 { None } else { Some(n) };
                                self.make_link(rel, *days);
                            }
                            if !self.server_settings().sharing {
                                ui.add_space(4.0);
                                ui.label(RichText::new(t("Sharing is switched off, so this link doesn't work right now.")).font(font(12.5)).color(pal.danger));
                            }
                            ui.add_space(12.0);
                            button_row(ui, |ui| {
                                ui.spacing_mut().item_spacing.x = 8.0;
                                if primary_button(ui, t("Copy link"), Some(Icon::Copy), None).clicked() {
                                    ui.ctx().copy_text(address.clone());
                                    self.toast(t("Link copied"));
                                    keep = false;
                                }
                                if soft_button(ui, t("Close"), None, &pal, false).clicked() {
                                    keep = false;
                                }
                                if soft_button(ui, t("Stop sharing"), None, &pal, true).clicked() {
                                    self.actions.push(Action::StopLink(link.token.clone()));
                                    keep = false;
                                }
                            });
                        }
                        None => {
                            let is_dir = self.known(&model::abs(&self.home, rel)).map(|e| e.is_dir).unwrap_or(false);
                            body(ui, &if is_dir { tf("Make a link to \"{name}\". Whoever has it can download the files in this folder, without signing in.", &[("name", &name)]) } else { tf("Make a link to \"{name}\". Whoever has it can download this file, without signing in.", &[("name", &name)]) });
                            ui.add_space(6.0);
                            ui.label(RichText::new(t("Let it end after")).font(font(12.5)).color(pal.faint));
                            if let Some(pick) = segmented(ui, &choices, &current, &pal) {
                                let n: u64 = pick.parse().unwrap_or(0);
                                *days = if n == 0 { None } else { Some(n) };
                            }
                            let (ok, cancel) = buttons(ui, t("Make link"), false);
                            if ok || enter {
                                self.make_link(rel, *days);
                            }
                            keep &= !cancel;
                        }
                    }
                }
                Dialog::ShareWith { rel, chosen, writable } => {
                    let name = std::path::Path::new(rel.as_str()).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                    title(ui, t("Share with people"));
                    body(ui, &tf("The people and groups you choose see \"{name}\" under \"Shared with me\". They can't share it on.", &[("name", &name)]));
                    ui.add_space(4.0);
                    let have: Vec<String> = self.shares_of(rel).iter().map(|s| self.share_key(s)).collect();
                    match (self.people.clone(), self.share_groups.clone()) {
                        (None, _) | (_, None) => {
                            ui.spinner();
                        }
                        (Some(people), Some(groups)) if people.is_empty() && groups.is_empty() => {
                            body(ui, t("There is nobody else here yet. An admin can add people in the control panel."));
                        }
                        (Some(people), Some(groups)) => {
                            // Groups first, then people: (key, shown, grey words at the end).
                            let mut rows: Vec<(String, String, String)> = groups.iter().map(|g| (format!("{}{}", crate::app::GROUP_MARK, g.id), g.name.clone(), "group".to_string())).collect();
                            rows.extend(people.iter().map(|p| {
                                let shown = p.shown_name().to_string();
                                let extra = if !shown.eq_ignore_ascii_case(&p.name) { p.name.clone() } else { String::new() };
                                (p.name.clone(), shown, extra)
                            }));
                            Frame::new().fill(pal.card).stroke(Stroke::new(1.0, pal.border)).corner_radius(CornerRadius::same(10)).inner_margin(Margin::same(6)).show(ui, |ui| {
                                ui.spacing_mut().item_spacing.y = 1.0;
                                ScrollArea::vertical().max_height(220.0).auto_shrink([false, true]).show_rows(ui, 30.0, rows.len(), |ui, range| {
                                    for i in range {
                                        let (key, shown, extra) = &rows[i];
                                        let right = match (have.contains(key), extra.as_str()) {
                                            (true, "group") => t("group · has it").to_string(),
                                            (true, _) => t("has it").to_string(),
                                            (false, "group") => t("group").to_string(),
                                            (false, _) => extra.clone(),
                                        };
                                        if tick_row(ui, shown, &right, chosen.contains(key), &pal) && !chosen.remove(key) {
                                            chosen.insert(key.clone());
                                        }
                                    }
                                });
                            });
                        }
                    }
                    ui.add_space(6.0);
                    ui.label(RichText::new(t("Access")).font(font(12.5)).color(pal.faint));
                    if let Some(pick) = segmented(ui, &[("look", t("Can view")), ("change", t("Can edit"))], if *writable { "change" } else { "look" }, &pal) {
                        *writable = pick == "change";
                    }
                    ui.label(RichText::new(if *writable { t("They can add, rename and remove things in it. What they remove goes to your trash.") } else { t("They can open and download what is in it, nothing more.") }).font(font(12.5)).color(pal.subtle));
                    if have.iter().any(|n| !chosen.contains(n)) {
                        ui.label(RichText::new(t("To stop sharing with someone, end it in \"Shared by me\".")).font(font(12.5)).color(pal.subtle));
                    }
                    show_error(ui);
                    let (ok, cancel) = buttons(ui, t("Share"), false);
                    if ok {
                        let names: Vec<String> = chosen.iter().cloned().collect();
                        keep = problem(ui, self.share_with(rel, names, *writable));
                    }
                    keep &= !cancel;
                }
                Dialog::PickFolder { section, list, error } => {
                    title(ui, if *section { t("The folder of the shared section") } else { t("The folder for external storage") });
                    body(ui, t("The volumes given to the container (under /mnt, unless set otherwise)."));
                    ui.add_space(2.0);
                    let mut open: Option<String> = None;
                    match list {
                        None => {
                            ui.spinner();
                        }
                        Some(l) => {
                            Frame::new().fill(pal.card).stroke(Stroke::new(1.0, pal.border)).corner_radius(CornerRadius::same(10)).inner_margin(Margin::symmetric(12, 8)).show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                ui.add(egui::Label::new(RichText::new(&l.path).font(mono(12.5)).color(pal.text)).wrap());
                            });
                            Frame::new().fill(pal.card).stroke(Stroke::new(1.0, pal.border)).corner_radius(CornerRadius::same(10)).inner_margin(Margin::same(6)).show(ui, |ui| {
                                ui.spacing_mut().item_spacing.y = 1.0;
                                let mut rows: Vec<(String, String, Icon)> = Vec::new();
                                if let Some(parent) = &l.parent {
                                    rows.push((parent.clone(), t("Up one folder").into(), Icon::Up));
                                }
                                for f in &l.folders {
                                    let full = if l.path.ends_with('/') { format!("{}{f}", l.path) } else { format!("{}/{f}", l.path) };
                                    rows.push((full, f.clone(), Icon::Folder));
                                }
                                if rows.is_empty() {
                                    ui.label(RichText::new(t("No folders here. Give the container a volume under this folder, then look again.")).font(font(13.0)).color(pal.subtle));
                                }
                                ScrollArea::vertical().max_height(260.0).auto_shrink([false, false]).show_rows(ui, 30.0, rows.len(), |ui, range| {
                                    for i in range {
                                        let (full, label, icon) = &rows[i];
                                        let (row, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 30.0), Sense::click());
                                        if resp.hovered() {
                                            ui.painter().rect_filled(row, CornerRadius::same(7), pal.hover);
                                        }
                                        icons::draw(ui.painter(), Rect::from_min_size(Pos2::new(row.min.x + 8.0, row.center().y - 8.0), egui::vec2(16.0, 16.0)), *icon, theme::kind_color(Kind::Folder));
                                        let g = elided(ui.painter(), label, font(13.5), pal.text, row.width() - 40.0);
                                        ui.painter().galley(Pos2::new(row.min.x + 32.0, row.center().y - g.size().y / 2.0), g, pal.text);
                                        if resp.clicked() {
                                            open = Some(full.clone());
                                        }
                                    }
                                });
                            });
                        }
                    }
                    if let Some(e) = error {
                        ui.label(RichText::new(e.as_str()).font(font(12.5)).color(pal.danger));
                    }
                    let (ok, cancel) = buttons(ui, t("Choose this folder"), false);
                    if ok {
                        if let Some(l) = list {
                            if *section {
                                self.forms.section_folder = Some(l.path.clone());
                            } else {
                                // (The new storage's form while it is open, else the one being changed.)
                                match self.forms.mount_edit.as_mut().filter(|_| self.forms.adding != Some("mounts")) {
                                    Some(e) => e.fields.folder = Some(l.path.clone()),
                                    None => self.forms.new_mount.folder = Some(l.path.clone()),
                                }
                            }
                            keep = false;
                        }
                    }
                    keep &= !cancel;
                    if let Some(path) = open {
                        self.pick_folder_at(path);
                    }
                }
            }
        });
        // (Nor does a password shown once go away by a stray click or key: only by Done.)
        let welcome = matches!(d, Dialog::Welcome { .. } | Dialog::MadePassword { .. });
        if (escape || modal.should_close()) && !welcome {
            keep = false;
        }
        if !keep {
            ctx.memory_mut(|m| m.data.remove::<String>(egui::Id::unique("dialog-error")));
        }
        if keep && self.dialog.is_none() {
            self.dialog = Some(d);
        }
    }

    // ───────────────────────── messages ─────────────────────────

    pub fn toasts_ui(&mut self, ctx: &egui::Context) {
        if self.toasts.is_empty() {
            return;
        }
        let pal = self.pal;
        egui::Area::new(egui::Id::unique("toasts")).anchor(Align2::CENTER_BOTTOM, egui::vec2(0.0, -crate::uploads::above_uploads(ctx, 22.0))).order(egui::Order::Tooltip).interactable(false).show(ctx, |ui| {
            ui.with_layout(Layout::top_down(Align::Center), |ui| {
                for t in &self.toasts {
                    let fade = ((TOAST_SECONDS - t.at.elapsed().as_secs_f32()) / 0.4).clamp(0.0, 1.0);
                    let (fill, ink) = if pal.dark { (Color32::from_rgb(240, 242, 248), Color32::from_rgb(22, 25, 34)) } else { (Color32::from_rgb(27, 31, 42), Color32::WHITE) };
                    Frame::new().fill(fill.gamma_multiply(fade)).corner_radius(CornerRadius::same(11)).inner_margin(Margin::symmetric(16, 9)).show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let (dot, _) = ui.allocate_exact_size(egui::vec2(10.0, 18.0), Sense::hover());
                            ui.painter().circle_filled(dot.center(), 4.0, if t.bad { pal.danger } else { pal.good }.gamma_multiply(fade));
                            ui.label(RichText::new(&t.text).font(font(13.5)).color(ink.gamma_multiply(fade)));
                        });
                    });
                    ui.add_space(4.0);
                }
            });
        });
    }

    /// For a few seconds after a move: what was moved, and a button that puts it back.
    pub fn undo_ui(&mut self, ctx: &egui::Context) {
        const SECONDS: f32 = 8.0;
        let Some(u) = &self.undo else { return };
        if u.at.elapsed().as_secs_f32() > SECONDS || u.root != self.root_id() {
            self.undo = None;
            return;
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(500));
        let pal = self.pal;
        let text = u.text.clone();
        let mut undo = false;
        egui::Area::new(egui::Id::unique("undo")).anchor(Align2::CENTER_BOTTOM, egui::vec2(0.0, -crate::uploads::above_uploads(ctx, 24.0))).order(egui::Order::Foreground).show(ctx, |ui| {
            Frame::new().fill(pal.raised).stroke(Stroke::new(1.0, pal.border)).corner_radius(CornerRadius::same(11)).inner_margin(Margin::symmetric(14, 7)).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&text).font(font(13.5)).color(pal.text));
                    ui.add_space(8.0);
                    undo = soft_button(ui, t("Undo"), Some(Icon::Restore), &pal, false).clicked();
                });
            });
        });
        if undo {
            self.undo_move();
        }
    }

    /// While files are held over the window: says where they will land.
    pub fn drop_hint(&mut self, ctx: &egui::Context) {
        if ctx.input(|i| i.raw.hovered_files.is_empty()) {
            return;
        }
        let pal = self.pal;
        // Over a folder: into that folder. Anywhere else: into the folder being shown.
        let dir = match &self.drop_at {
            Some(crate::app::DropAt::Folder(p)) => p.clone(),
            _ => self.current_dir(),
        };
        let name = if dir == self.home { self.root_name() } else { dir.file_name().unwrap_or_default().to_string_lossy().to_string() };
        let screen = ctx.content_rect();
        let p = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("drop")));
        // (A light veil and a line at the bottom, so the folders stay visible to aim at.)
        p.rect_filled(screen, 0.0, Color32::from_black_alpha(50));
        let text = if self.place == crate::app::Place::Pads { tf("Drop to keep it in \"{folder}\" and put its place in the pad", &[("folder", &fileflop_shared::pad::PAD_FOLDER)]) } else { tf("Drop to add to \"{name}\"", &[("name", &name)]) };
        let w = (text_width(&p, &text, font(15.0)) + 76.0).min(screen.width() - 24.0);
        let box_ = Rect::from_center_size(egui::pos2(screen.center().x, screen.max.y - 56.0), egui::vec2(w, 52.0));
        p.rect(box_, CornerRadius::same(14), pal.raised, Stroke::new(2.0, pal.accent), StrokeKind::Inside);
        icons::draw(&p, Rect::from_center_size(egui::pos2(box_.min.x + 30.0, box_.center().y), egui::vec2(22.0, 22.0)), Icon::Upload, pal.accent);
        p.text(egui::pos2(box_.min.x + 54.0, box_.center().y), Align2::LEFT_CENTER, text, font(15.0), pal.text);
        ctx.request_repaint();
    }
}

impl FileflopApp {
    /// How the page looks: the zoom (when `with_zoom`), then the themes. On the settings page, and in the
    /// top bar's panel (which has the zoom only when the bar has no room for it).
    pub fn looks(&mut self, ui: &mut Ui, with_zoom: bool) {
        let pal = self.pal;
        let ctx = ui.ctx().clone();
        if with_zoom {
            ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), 32.0), Layout::left_to_right(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                ui.label(RichText::new(t("Zoom")).font(font(13.0)).color(pal.subtle));
                ui.add_space(8.0);
                self.zoom_buttons(ui);
            });
            ui.add_space(10.0);
        }
        // ("auto" is this Fileflop's default theme when an admin chose one.)
        let default = self.site_looks().theme;
        let auto = if default.is_empty() { theme::theme_name("auto").to_string() } else { tf("Default here: {theme}", &[("theme", &theme::theme_name(&default))]) };
        if let Some(pick) = theme_chooser(ui, &self.settings.theme.clone(), &auto, &pal) {
            self.settings.theme = pick;
            self.save_settings();
            self.apply_theme(&ctx);
        }
    }

    /// The width `zoom_buttons` takes.
    pub const ZOOM_BUTTONS_WIDTH: f32 = 32.0 + 4.0 + ZOOM_LABEL_WIDTH + 4.0 + 32.0;

    /// Smaller, the zoom (a click goes back to 100 %), bigger; always left to right.
    pub fn zoom_buttons(&mut self, ui: &mut Ui) {
        use fileflop_shared::meta::{zoom_step, ZOOM_MAX, ZOOM_MIN};
        let pal = self.pal;
        let ctx = ui.ctx().clone();
        let zoom = self.settings.zoom;
        ui.allocate_ui_with_layout(egui::vec2(Self::ZOOM_BUTTONS_WIDTH, 32.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let mut to = None;
            if icon_button(ui, Icon::Minus, t("Smaller"), &pal, false, zoom > ZOOM_MIN + 0.005).clicked() {
                to = Some(zoom_step(zoom, false));
            }
            // (A fixed width, so the buttons don't move between "80 %" and "100 %".)
            let (rect, resp) = ui.allocate_exact_size(egui::vec2(ZOOM_LABEL_WIDTH, 32.0), Sense::click());
            let at_100 = (zoom - 1.0).abs() < 0.005;
            if resp.hovered() && !at_100 {
                ui.painter().rect_filled(rect, CornerRadius::same(8), pal.hover);
            }
            ui.painter().text(rect.center(), Align2::CENTER_CENTER, format!("{:.0} %", zoom * 100.0), font(13.0), pal.text);
            let resp = if at_100 { resp.on_hover_text(t("The zoom")) } else { resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(t("Back to 100 %")) };
            if resp.clicked() && !at_100 {
                to = Some(1.0);
            }
            if icon_button(ui, Icon::Plus, t("Bigger"), &pal, false, zoom < ZOOM_MAX - 0.005).clicked() {
                to = Some(zoom_step(zoom, true));
            }
            if let Some(z) = to {
                self.set_zoom(&ctx, z);
            }
        });
    }
}

/// How wide the zoom's percentage is.
const ZOOM_LABEL_WIDTH: f32 = 52.0;

/// The theme chooser: Fileflop's own looks, then the fifteen themes as cards with their three dots.
/// Returns the chosen setting when one is clicked.
/// `auto_label`: what "auto" is called here.
pub fn theme_chooser(ui: &mut egui::Ui, current: &str, auto_label: &str, pal: &theme::Pal) -> Option<String> {
    let mut pick = None;
    let own: [(&str, [Color32; 3]); 3] = [
        // "Like the system": Sand's paper, Ember's night, and Sand's own colour.
        ("auto", [Color32::from_rgb(0xF4, 0xEF, 0xE6), Color32::from_rgb(0x15, 0x11, 0x10), theme::theme_def(theme::AUTO_LIGHT).map(|t| Color32::from_rgb(t.primary[0], t.primary[1], t.primary[2])).unwrap_or(pal.accent)]),
        (theme::OWN_NIGHT, [Color32::from_rgb(15, 17, 23), Color32::from_rgb(122, 134, 255), Color32::from_rgb(26, 214, 204)]),
        (theme::OWN_DAY, [Color32::from_rgb(247, 248, 252), Color32::from_rgb(79, 70, 229), Color32::from_rgb(26, 214, 204)]),
    ];
    let rgb = |c: [u8; 3]| Color32::from_rgb(c[0], c[1], c[2]);
    let mut group = |ui: &mut egui::Ui, title: &str, items: Vec<(&str, [Color32; 3])>| {
        ui.label(egui::RichText::new(title).font(font(12.0)).color(pal.faint));
        ui.add_space(2.0);
        // All of a group as wide as its longest name needs, or a little wider to fill the line.
        let name_of = |id: &str| if id == "auto" { auto_label.to_string() } else { theme::theme_name(id).to_string() };
        // (Light and dark ones alike, so they stand in the same columns.)
        let ids: Vec<&str> = if items.iter().any(|(id, _)| *id == "auto") { items.iter().map(|i| i.0).collect() } else { crate::themes::THEMES.iter().map(|t| t.id).collect() };
        let need = ids.iter().map(|id| crate::widgets::text_width(ui.painter(), &name_of(id), font(13.0)) + 74.0).fold(128.0, f32::max);
        let room = ui.available_width();
        let on_a_line = ((room + 8.0) / (need + 8.0)).floor().clamp(1.0, ids.len() as f32);
        let w = ((room - (on_a_line - 1.0) * 8.0) / on_a_line - 0.5).floor().clamp(need.min(room), need * 1.35);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
            for (id, dots) in items {
                let name = name_of(id);
                let on = current == id;
                let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, 38.0), Sense::click());
                let fill = if on { pal.accent_soft } else if resp.hovered() { pal.hover } else { pal.raised };
                ui.painter().rect(rect, CornerRadius::same(10), fill, Stroke::new(if on { 1.5 } else { 1.0 }, if on { pal.accent } else { pal.border }), StrokeKind::Inside);
                for (i, c) in dots.iter().enumerate() {
                    let center = egui::pos2(rect.min.x + 17.0 + i as f32 * 12.0, rect.center().y);
                    ui.painter().circle(center, 7.0, *c, Stroke::new(1.0, pal.border));
                }
                ui.painter().text(egui::pos2(rect.min.x + 56.0, rect.center().y), Align2::LEFT_CENTER, name, font(13.0), pal.text);
                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    pick = Some(id.to_string());
                }
            }
        });
        ui.add_space(8.0);
    };
    group(ui, t("Default"), own.to_vec());
    group(ui, t("Light"), crate::themes::THEMES.iter().filter(|t| !t.dark).map(|t| (t.id, [rgb(t.swatches[0]), rgb(t.swatches[1]), rgb(t.swatches[2])])).collect());
    group(ui, t("Dark"), crate::themes::THEMES.iter().filter(|t| t.dark).map(|t| (t.id, [rgb(t.swatches[0]), rgb(t.swatches[1]), rgb(t.swatches[2])])).collect());
    pick
}
