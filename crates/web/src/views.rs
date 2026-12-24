//! The main window: the side list, the top bar, the files as tiles or rows (as columns: `columns.rs`), and
//! the details panel.

use crate::theme::display;
use fileflop_shared::api::RootKind;
use crate::app::{Action, Dialog, DropAt, FileflopApp, Place};
use crate::row_acts::RowAct;
use crate::icons::{self, Icon};
use crate::lang::{t, tf, tn, tnf};
use crate::model::{self, Entry, Kind, SortKey};
use crate::theme::{self, font, mono, Pal};
use fileflop_shared::meta::FilesView;
use crate::widgets::*;
use eframe::egui::{self, Align, Align2, Color32, CornerRadius, Frame, Layout, Margin, Pos2, Rect, RichText, ScrollArea, Sense, Stroke, StrokeKind, Ui};
use std::path::Path;

pub const SIDE_WIDTH: f32 = 236.0;
pub const TOP_HEIGHT: f32 = 58.0;
pub const DETAILS_WIDTH: f32 = 300.0;
/// The room at the left of the details panel where its edge is pulled.
const DETAILS_GRIP: i8 = 12;
/// A details panel pulled wide still leaves the files this much.
const FILES_LEAST: f32 = 440.0;
/// Narrower than this, the details panel only shows when asked for.
const NARROW: f32 = 1000.0;
/// Narrower than this, the side list too.
const TINY: f32 = 760.0;
/// The person's name in the top bar is cut short beyond this.
const CHIP_NAME_MAX: f32 = 130.0;
/// The search box in the top bar: as wide as it gets, and the least in a window that isn't small.
const SEARCH_WIDE: f32 = 400.0;
const SEARCH_LEAST: f32 = 160.0;
/// Where the width the path wants is kept from one drawing to the next.
const CRUMBS_WANT: &str = "top bar: path width";
/// Where the list notes which chosen columns a narrow window leaves out (for the column chooser).
const LEFT_OUT: &str = "list: columns left out";
/// The room of the small arrow after the last part of the path (it opens the folder's menu).
const MENU_ARROW: f32 = 16.0;
/// Tiles are at least this wide; the row is filled evenly.
pub const TILE_MIN_WIDTH: f32 = 158.0;
pub const TILE_GAP: f32 = 14.0;
pub const ROW_HEIGHT: f32 = 44.0;

/// Paints a picture into `rect`: filling it (cropped) or fitted inside it.
pub fn paint_texture(ui: &Ui, tex: &egui::TextureHandle, rect: Rect, cover: bool, radius: u8) {
    let [tw, th] = tex.size();
    if tw == 0 || th == 0 {
        return;
    }
    let (ta, ra) = (tw as f32 / th as f32, rect.width() / rect.height());
    if cover {
        let uv = if ta > ra {
            let w = ra / ta;
            Rect::from_min_max(Pos2::new(0.5 - w / 2.0, 0.0), Pos2::new(0.5 + w / 2.0, 1.0))
        } else {
            let h = ta / ra;
            // Tall pictures keep their upper part (faces are usually there).
            let top = (0.5 - h / 2.0) * 0.6;
            Rect::from_min_max(Pos2::new(0.0, top), Pos2::new(1.0, top + h))
        };
        egui::Image::new(tex).uv(uv).corner_radius(CornerRadius::same(radius)).paint_at(ui, rect);
    } else {
        let size = if ta > ra { egui::vec2(rect.width(), rect.width() / ta) } else { egui::vec2(rect.height() * ta, rect.height()) };
        egui::Image::new(tex).corner_radius(CornerRadius::same(radius.min(4))).paint_at(ui, Rect::from_center_size(rect.center(), size));
    }
}

pub fn menu_check(ui: &mut Ui, checked: bool, label: &str, pal: &Pal) -> bool {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width().max(190.0), 30.0), Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(rect, CornerRadius::same(7), pal.hover);
    }
    if checked {
        icons::draw(ui.painter(), Rect::from_min_size(Pos2::new(rect.min.x + 8.0, rect.center().y - 7.0), egui::vec2(14.0, 14.0)), Icon::Check, pal.accent);
    }
    ui.painter().text(Pos2::new(rect.min.x + 32.0, rect.center().y), Align2::LEFT_CENTER, label, font(13.5), pal.text);
    if resp.clicked() {
        ui.close();
        return true;
    }
    false
}

/// A line of a menu with a tick when on; the menu stays open, so several can be switched in a row.
pub fn menu_toggle(ui: &mut Ui, on: bool, label: &str, pal: &Pal) -> bool {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width().max(190.0), 30.0), Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(rect, CornerRadius::same(7), pal.hover);
    }
    let b = Rect::from_center_size(Pos2::new(rect.min.x + 15.0, rect.center().y), egui::vec2(16.0, 16.0));
    tick_box(ui.painter(), b, if on { Tick::All } else { Tick::None }, pal);
    ui.painter().text(Pos2::new(rect.min.x + 32.0, rect.center().y), Align2::LEFT_CENTER, label, font(13.5), pal.text);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// How a tick box looks: empty, ticked, or (the heading's) some ticked.
#[derive(Clone, Copy, PartialEq)]
enum Tick {
    None,
    Some,
    All,
}

/// A tick box drawn into `rect` (about 16 points square).
fn tick_box(p: &egui::Painter, rect: Rect, tick: Tick, pal: &Pal) {
    if tick == Tick::None {
        p.rect(rect, CornerRadius::same(4), pal.card, Stroke::new(1.5, pal.faint), StrokeKind::Inside);
        return;
    }
    p.rect_filled(rect, CornerRadius::same(4), pal.accent);
    if tick == Tick::All {
        icons::draw(p, rect.shrink(1.5), Icon::Check, pal.on_accent);
    } else {
        p.line_segment([Pos2::new(rect.min.x + 4.0, rect.center().y), Pos2::new(rect.max.x - 4.0, rect.center().y)], Stroke::new(2.0, pal.on_accent));
    }
}

/// The badge after a name with the file's ending ("MD"), its left edge at `x`; returns how wide it is.
fn kind_badge(p: &egui::Painter, x: f32, y: f32, text: &str, selected: bool, pal: &Pal) -> f32 {
    let g = p.layout_no_wrap(text.to_string(), font(10.0), pal.accent);
    let r = Rect::from_min_size(Pos2::new(x, y - 8.0), egui::vec2(g.size().x + 10.0, 16.0));
    p.rect(r, CornerRadius::same(4), if selected { pal.card } else { pal.accent_soft }, Stroke::new(1.0, pal.accent.gamma_multiply(0.3)), StrokeKind::Inside);
    p.galley(Pos2::new(r.min.x + 5.0, r.center().y - g.size().y / 2.0), g, pal.accent);
    r.width()
}

/// The space `kind_badge` takes, before drawing it.
fn kind_badge_width(p: &egui::Painter, text: &str) -> f32 {
    text_width(p, text, font(10.0)) + 10.0
}

/// The mark beside the name of a file changed in the last day: a small dot. (A guess at what is wanted;
/// to take it away, make this draw nothing and `LATELY_WIDTH` 0.)
fn lately_mark(p: &egui::Painter, x: f32, y: f32, pal: &Pal) {
    p.circle_filled(Pos2::new(x + 4.0, y), 3.5, pal.accent);
}
const LATELY_WIDTH: f32 = 8.0;

/// A small picture of a text file: a sheet with its first lines. Big enough, the lines are written in
/// small letters; smaller, they are bars as long as the lines.
fn text_head(p: &egui::Painter, rect: Rect, lines: &[String], pal: &Pal) {
    let small = rect.height() < 60.0;
    let sheet = if small { Rect::from_center_size(rect.center(), egui::vec2(rect.height() * 0.8, rect.height())) } else { rect };
    p.rect(sheet, CornerRadius::same(if small { 3 } else { 6 }), theme::mix(pal.card, pal.text, 0.05), Stroke::new(1.0, pal.border), StrokeKind::Inside);
    let inner = sheet.shrink(if small { 3.5 } else { 8.0 });
    if small {
        let step = 3.0;
        let most = inner.width();
        for (i, l) in lines.iter().take(((inner.height() + 1.0) / step) as usize).enumerate() {
            let len = l.trim_end().chars().count();
            if len == 0 {
                continue;
            }
            let indent = (l.chars().take_while(|c| *c == ' ').count() as f32 * 0.8).min(most * 0.4);
            let w = (len as f32 * 0.8).min(most - indent).max(2.0);
            let y = inner.min.y + i as f32 * step + 0.75;
            p.line_segment([Pos2::new(inner.min.x + indent, y), Pos2::new(inner.min.x + indent + w, y)], Stroke::new(1.2, pal.faint));
        }
        return;
    }
    let p = p.with_clip_rect(inner.intersect(p.clip_rect()));
    let f = mono(6.5);
    let step = 8.5;
    for (i, l) in lines.iter().enumerate() {
        let y = inner.min.y + i as f32 * step;
        if y > inner.max.y {
            break;
        }
        p.text(Pos2::new(inner.min.x, y), Align2::LEFT_TOP, l, f.clone(), pal.subtle);
    }
}

impl FileflopApp {
    pub fn draw(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let pal = self.pal;
        if self.user.is_none() {
            // Nobody is signed in: the sign-in screen, or (at the very first start) just the welcome question.
            let first_start = matches!(self.dialog, Some(Dialog::Welcome { .. }));
            egui::CentralPanel::default().frame(Frame::new().fill(pal.bg)).show(ui, |ui| {
                if self.site_looks().sign_in_background == "scenic" {
                    crate::scene::paint(ui.painter(), ui.max_rect(), &pal);
                }
                if !first_start {
                    self.sign_in_screen(ui);
                }
            });
            self.dialogs(&ctx);
            self.toasts_ui(&ctx);
            return;
        }
        if self.compare.is_some() {
            egui::CentralPanel::default().frame(Frame::new().fill(pal.bg)).show(ui, |ui| self.compare_ui(ui));
        } else if self.text_editor.is_some() {
            egui::CentralPanel::default().frame(Frame::new().fill(pal.bg)).show(ui, |ui| self.text_editor_ui(ui));
        } else if self.viewer.is_some() {
            egui::CentralPanel::default().frame(Frame::new().fill(pal.bg)).show(ui, |ui| self.viewer_ui(ui));
        } else {
            let width = ui.max_rect().width();
            self.narrow = width < NARROW;
            self.tiny = width < TINY;
            if !self.tiny {
                self.side_open = false;
            }
            if !self.narrow {
                self.details_open = false;
            }
            if self.place == Place::Panel {
                self.panel_ui(ui);
                self.dialogs(&ctx);
                self.toasts_ui(&ctx);
                self.uploads_ui(&ctx);
                return;
            }
            // The sign-in screen's painted sky and hills behind the files, under a veil of the page's colour: clear
            // at the foot of the window, and stepping back when the files reach down there.
            let scenic = self.site_looks().sign_in_background == "scenic";
            if scenic {
                let all = ui.max_rect();
                // (As the page was last drawn; a page that doesn't say is taken to reach the foot.)
                let low = self.page_low.take().map(|y| ((y - all.min.y) / all.height().max(1.0)).clamp(0.0, 1.0)).unwrap_or(1.0);
                let low = ctx.animate_value_with_time(egui::Id::unique("scene: how low the files reach"), low, 0.25);
                crate::scene::behind(ui.painter(), all, &pal, low);
            }
            let page = if scenic { Color32::TRANSPARENT } else { pal.bg };
            if if self.tiny { self.side_open } else { self.settings.side } {
                let side = egui::Panel::left("side")
                    .exact_size(SIDE_WIDTH)
                    .resizable(false)
                    .show_separator_line(!self.tiny)
                    .frame(Frame::new().fill(pal.side).inner_margin(Margin::symmetric(12, 12)))
                    .show(ui, |ui| self.sidebar(ui));
                // In a tiny window the list closes again once something in it is chosen.
                // (Not when a menu was opened there, or a row moved from its menu: it stays for the next step.)
                let chose = ctx.input(|i| i.pointer.primary_clicked() && i.pointer.interact_pos().is_some_and(|p| side.response.rect.contains(p)));
                let kept = std::mem::take(&mut self.side.keep_open);
                if self.tiny && chose && !kept {
                    self.side_open = false;
                }
            }
            egui::Panel::top("top")
                .exact_size(TOP_HEIGHT)
                .show_separator_line(false)
                .frame(Frame::new().fill(page).inner_margin(Margin::symmetric(18, 0)))
                .show(ui, |ui| self.topbar(ui));
            // The Scratchpad beside the files (the split view), at the far right; its left edge is pulled.
            let split = self.pad_split_wanted();
            if split {
                let most = (ui.available_width() - crate::pads::SPLIT_LEAVES).max(crate::pads::SPLIT_LEAST);
                let width = self.settings.pads_split_width.clamp(crate::pads::SPLIT_LEAST, most);
                egui::Panel::right("pad-split")
                    .exact_size(width)
                    .resizable(false)
                    .show_separator_line(false)
                    .frame(Frame::new().fill(page).inner_margin(Margin { left: 14, right: 12, top: 0, bottom: 18 }))
                    .show(ui, |ui| self.pads_split(ui));
            }
            let beside: i8 = if split { 4 } else { 18 };
            let browsing = !matches!(self.place, Place::Shared | Place::Trash | Place::Settings | Place::Pads | Place::Remote | Place::Panel) && !self.nothing_to_browse();
            // (Shown always, only while something is selected, or not at all: the person's choice.)
            let wanted = if self.narrow { self.details_open } else { self.settings.details && (!self.settings.details_auto || !self.selection.is_empty()) };
            // Its left edge is pulled (not in a narrow window, where it is as wide as always): the width is the
            // person's, as long as the files keep their least room.
            let details_shown = browsing && wanted;
            let grip: i8 = if self.narrow { 0 } else { DETAILS_GRIP };
            if details_shown {
                let room = ui.available_width();
                let width = if self.narrow { DETAILS_WIDTH } else { fileflop_shared::columns::details_in(self.settings.details_width, room, FILES_LEAST) };
                egui::Panel::right("details")
                    .exact_size(width + grip as f32)
                    .resizable(false)
                    .show_separator_line(false)
                    .frame(Frame::new().fill(page).inner_margin(Margin { left: grip, right: beside, top: 0, bottom: 18 }))
                    .show(ui, |ui| {
                        if grip > 0 {
                            let inner = ui.max_rect();
                            let edge = Rect::from_min_max(Pos2::new(inner.min.x - grip as f32, inner.min.y), Pos2::new(inner.min.x - 1.0, inner.max.y - 18.0));
                            let pull = self.pull_edge(ui, edge, "details", true, t("Pull: a wider or narrower details panel. Double-click: as it was."));
                            if let Some(x) = pull.at {
                                let right = inner.max.x + beside as f32;
                                self.settings.details_width = fileflop_shared::columns::details_in(right - x - grip as f32 / 2.0, room, FILES_LEAST);
                            }
                            if pull.reset {
                                self.settings.details_width = fileflop_shared::columns::DETAILS_USUAL;
                                self.save_settings();
                            }
                        }
                        Frame::new().fill(pal.card).stroke(Stroke::new(1.0, pal.border)).corner_radius(CornerRadius::same(14)).inner_margin(Margin::same(16)).show(ui, |ui| {
                            ui.set_min_height(ui.available_height());
                            let top = ui.max_rect().right_top();
                            self.details(ui);
                            // Hiding it, from the panel itself (the button in the bar above brings it back).
                            let close = Rect::from_min_size(Pos2::new(top.x - 28.0, top.y - 2.0), egui::vec2(30.0, 30.0));
                            if ui.put(close, |ui: &mut Ui| icon_button(ui, Icon::Close, t("Hide details"), &pal, false, true)).clicked() {
                                if self.narrow {
                                    self.details_open = false;
                                } else {
                                    self.settings.details = false;
                                    self.save_settings();
                                }
                            }
                        });
                    });
            }
            // (The grip of the details panel's edge sits in the room between the files and it.)
            let right = if details_shown { (beside - grip).max(0) } else { beside };
            egui::CentralPanel::default().frame(Frame::new().fill(page).inner_margin(Margin { left: 18, right, top: 0, bottom: 0 })).show(ui, |ui| match self.place {
                Place::Shared => self.shared_page(ui),
                Place::Trash => self.trash_page(ui),
                Place::Settings => self.settings_page(ui),
                Place::Pads => self.pads_page(ui),
                Place::Remote => self.remote_page(ui),
                _ if self.nothing_to_browse() => self.no_places_page(ui),
                // (Their own files, on storage that can't be reached now: homes.rs on the server.)
                _ if self.home_away().is_some() => self.home_away_page(ui),
                _ => self.browser(ui),
            });
        }
        self.dialogs(&ctx);
        self.toasts_ui(&ctx);
        self.uploads_ui(&ctx);
        self.undo_ui(&ctx);
        self.drop_hint(&ctx);
    }

    /// Said by a page as it is drawn: what is written on it reaches down to `y` (for the scene behind it).
    pub fn page_reaches(&mut self, y: f32) {
        self.page_low = Some(self.page_low.map_or(y, |low| low.max(y)));
    }

    /// The same, for a page that scrolls.
    pub fn page_scrolls<R>(&mut self, out: &egui::scroll_area::ScrollAreaOutput<R>) {
        self.page_reaches(out.inner_rect.min.y + out.content_size.y.min(out.inner_rect.height()));
    }

    // ───────────────────────── the side list ─────────────────────────

    /// What "New" offers: files and folders from the computer, a new folder, a new pad.
    fn new_menu(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let may = self.may();
        ui.set_min_width(SIDE_WIDTH - 36.0);
        ui.spacing_mut().item_spacing.y = 1.0;
        if may.upload {
            if menu_row(ui, Icon::Upload, t("Add files…"), &pal, false) {
                self.actions.push(Action::AddFiles);
            }
            if self.features().folder_uploads && menu_row(ui, Icon::Folder, t("Add a folder…"), &pal, false) {
                self.choose_folder_upload();
            }
            menu_line(ui, &pal);
            if menu_row(ui, Icon::FolderPlus, t("New folder"), &pal, false) {
                self.dialog = Some(Dialog::NewFolder { name: t("New folder").into() });
            }
            if menu_row(ui, Icon::File, t("New text file"), &pal, false) {
                self.dialog = Some(Dialog::NewFile { name: t("New file.txt").into() });
            }
            if menu_row(ui, Icon::File, t("New Markdown file"), &pal, false) {
                self.dialog = Some(Dialog::NewFile { name: t("New file.md").into() });
            }
        }
        if may.pad && menu_row(ui, Icon::Pencil, t("New pad"), &pal, false) {
            self.pad_new("", "");
        }
    }

    fn sidebar(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        ui.spacing_mut().item_spacing.y = 2.0;
        let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 42.0), Sense::hover());
        egui::Image::new(&self.logo).paint_at(ui, self.logo_in(Rect::from_min_size(Pos2::new(rect.min.x + 4.0, rect.center().y - 17.0), egui::vec2(34.0, 34.0))));
        // This Fileflop's name (plan 022), cut to fit.
        let name = elided(ui.painter(), &self.site_looks().name, display(20.0), pal.text, rect.width() - 52.0);
        ui.painter().galley(Pos2::new(rect.min.x + 48.0, rect.center().y - name.size().y / 2.0), name, pal.text);
        ui.add_space(14.0);

        let remote = self.place == Place::Remote;
        let may = self.may();
        if self.no_places() && !remote {
            // Nothing to add anything to, and nothing to say about it here (the page says it).
        } else if !remote && !self.writable() {
            // Nothing can be added here: say so where the "New" button would be.
            let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 36.0), Sense::hover());
            ui.painter().rect(r, CornerRadius::same(10), pal.raised, Stroke::new(1.0, pal.border), egui::StrokeKind::Inside);
            icons::draw(ui.painter(), Rect::from_min_size(Pos2::new(r.min.x + 14.0, r.center().y - 8.0), egui::vec2(16.0, 16.0)), Icon::Lock, pal.subtle);
            ui.painter().text(Pos2::new(r.min.x + 40.0, r.center().y), Align2::LEFT_CENTER, t("You can look, not change"), font(13.0), pal.subtle);
        } else if remote {
            if may.upload && primary_button(ui, t("Send files…"), Some(Icon::Upload), Some(ui.available_width())).clicked() {
                self.actions.push(Action::AddFiles);
            }
        } else if may.upload || may.pad {
        let new = primary_button(ui, t("New"), Some(Icon::Plus), Some(ui.available_width()));
        egui::Popup::menu(&new).show(|ui| self.new_menu(ui));
        }
        ui.add_space(8.0);
        if may.pad && !self.settings.side_hidden.contains(fileflop_shared::start::PADS) {
            self.pads_button(ui);
        }
        ui.add_space(12.0);

        let at_home = matches!(&self.place, Place::Files(_));
        // Everything between the button and the bottom lines scrolls together, however many places there are.
        let bottom = 84.0 + (crate::room::HEIGHT - 30.0) + if self.is_admin() || self.may_open_panel_page("log") { 36.0 } else { 0.0 };
        let scrolled = ScrollArea::vertical().id_salt("side").max_height((ui.available_height() - bottom).max(80.0)).auto_shrink([false, false]).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        // The person's places and the fixed rows, then the folders other people shared with them, the collections and
        // the folders of the place shown: all as the person put them (places.rs).
        self.side_main(ui, at_home);
        self.side_parts(ui, at_home);
        });
        // More below than fits: the list fades out at the bottom, so a row is never cut with a hard edge.
        let view = scrolled.inner_rect;
        if scrolled.content_size.y - scrolled.state.clamped_offset().y > view.height() + 2.0 {
            let clear = Color32::from_rgba_unmultiplied(pal.side.r(), pal.side.g(), pal.side.b(), 0);
            let fade = Rect::from_min_max(Pos2::new(view.min.x, view.max.y - 28.0), view.max);
            let mut mesh = egui::Mesh::default();
            mesh.colored_vertex(fade.left_top(), clear);
            mesh.colored_vertex(fade.right_top(), clear);
            mesh.colored_vertex(fade.left_bottom(), pal.side);
            mesh.colored_vertex(fade.right_bottom(), pal.side);
            mesh.add_triangle(0, 1, 2);
            mesh.add_triangle(1, 2, 3);
            ui.painter().add(mesh);
        }

        ui.add_space(8.0);
        if !self.no_places() {
        // How full the place shown is and whether it is encrypted (room.rs); while that isn't known, how many files
        // it holds.
        let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), crate::room::HEIGHT), Sense::hover());
        if !self.side_room(ui, rect) {
        let rect = Rect::from_min_size(rect.min + egui::vec2(0.0, 6.0), egui::vec2(rect.width(), 30.0));
        let away = self.roots.get(self.root).is_some_and(|r| !r.away.is_empty());
        let (files, bytes, pictures) = self.index_numbers();
        let line = if away { t("Can't be reached right now").to_string() } else if self.index_ready { format!("{} · {}", tn(files, "1 file", "{n} files"), model::human_size(bytes)) } else { t("Reading your files…").to_string() };
        ui.painter().text(Pos2::new(rect.min.x + 10.0, rect.min.y + 8.0), Align2::LEFT_CENTER, line, font(12.0), pal.subtle);
        let bar = Rect::from_min_size(Pos2::new(rect.min.x + 10.0, rect.min.y + 21.0), egui::vec2(rect.width() - 20.0, 4.0));
        ui.painter().rect_filled(bar, CornerRadius::same(2), pal.border);
        // The bar shows how much of the files are pictures, as a small flourish of the brand colours.
        let share = if bytes > 0 { pictures as f32 / bytes as f32 } else { 0.0 };
        if share > 0.0 {
            gradient_rect(ui.painter(), Rect::from_min_size(bar.min, egui::vec2((bar.width() * share).max(6.0), 4.0)), 2.0, 1.0);
        }
        }
        }
        ui.add_space(6.0);
        if self.is_admin() && nav_row(ui, Icon::Sliders, t("Control panel"), None, self.place == Place::Panel, &pal).on_hover_text(t("Users, sign-in, shared sections, external storage, previews")).clicked() {
            // In a small window its list comes first.
            self.panel.show_list = true;
            self.actions.push(Action::Go(Place::Panel));
        } else if !self.is_admin() && self.may_open_panel_page("log") && nav_row(ui, Icon::Clock, t("Audit log"), None, false, &pal).clicked() {
            self.panel_page("log", None);
            self.actions.push(Action::Go(Place::Panel));
        }
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let w = ui.available_width() - 36.0;
            ui.allocate_ui_with_layout(egui::vec2(w, 34.0), Layout::top_down(Align::Min), |ui| {
                if nav_row(ui, Icon::Gear, t("My settings"), None, self.place == Place::Settings, &pal).clicked() {
                    self.actions.push(Action::Go(Place::Settings));
                }
            });
            let (icon, tip) = if pal.dark { (Icon::Sun, t("Switch to light")) } else { (Icon::Moon, t("Switch to dark")) };
            if icon_button(ui, icon, tip, &pal, false, true).clicked() {
                // Fileflop's own two looks switch between each other; everything else goes to Sand or Ember.
                // (Or to the light and dark themes this Fileflop was given.)
                let looks = self.site_looks();
                let or = |given: String, own: &str| if given.is_empty() { own.to_string() } else { given };
                self.settings.theme = match (self.settings.theme.as_str(), pal.dark) {
                    (theme::OWN_NIGHT, _) => theme::OWN_DAY.to_string(),
                    (theme::OWN_DAY, _) => theme::OWN_NIGHT.to_string(),
                    (_, true) => or(looks.auto_light, theme::AUTO_LIGHT),
                    (_, false) => or(looks.auto_dark, theme::AUTO_DARK),
                };
                self.save_settings();
                let ctx = ui.ctx().clone();
                self.apply_theme(&ctx);
            }
        });
    }

    /// The folders of the place shown.
    pub fn side_folders(&mut self, ui: &mut Ui) {
        let (pal, home) = (self.pal, self.home.clone());
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            if self.tree(ui, &home, 0) == 0 {
                ui.horizontal(|ui| {
                    ui.add_space(10.0);
                    ui.label(RichText::new(t("No folders yet")).font(font(12.5)).color(pal.faint));
                });
            }
        });
    }

    /// Draws the folders inside `dir` (and, when opened, what's inside those); returns how many there are at
    /// the top. The rows are worked out only when the folders or what is open changed, and only the rows that
    /// can be seen are drawn: the others just take their room.
    fn tree(&mut self, ui: &mut Ui, dir: &Path, depth: usize) -> usize {
        let pal = self.pal;
        let (rows, count) = self.tree_rows(dir, depth);
        for row in rows.iter() {
            let width = ui.available_width();
            if !ui.is_rect_visible(Rect::from_min_size(ui.cursor().min, egui::vec2(width, 30.0))) {
                ui.allocate_space(egui::vec2(width, 30.0));
                continue;
            }
            let (path, name, depth, has_children) = (&row.path, &row.name, row.depth, row.has_children);
            let open = self.tree_open.contains(path);
            let active = matches!(&self.place, Place::Files(d) if d == path);
            let (rect, resp) = ui.allocate_exact_size(egui::vec2(width, 30.0), Sense::click());
            let p = ui.painter();
            if active {
                p.rect_filled(rect, CornerRadius::same(8), pal.accent_soft);
            } else if resp.hovered() {
                p.rect_filled(rect, CornerRadius::same(8), pal.hover);
            }
            let x = rect.min.x + 6.0 + depth as f32 * 14.0;
            let arrow = Rect::from_min_size(Pos2::new(x, rect.center().y - 8.0), egui::vec2(16.0, 16.0));
            if has_children {
                icons::draw(p, arrow.shrink(2.5), if open { Icon::Down } else { Icon::Right }, pal.faint);
            }
            icons::draw(p, Rect::from_min_size(Pos2::new(x + 20.0, rect.center().y - 8.0), egui::vec2(16.0, 16.0)), Icon::Folder, if active { pal.accent } else { theme::kind_color(Kind::Folder) });
            let g = elided(p, name, font(13.5), pal.text, rect.max.x - x - 50.0);
            p.galley(Pos2::new(x + 43.0, rect.center().y - g.size().y / 2.0), g, pal.text);
            if resp.clicked() {
                let on_arrow = has_children && resp.interact_pointer_pos().map(|pos| arrow.expand(4.0).contains(pos)).unwrap_or(false);
                if on_arrow {
                    if open {
                        self.tree_open.remove(path);
                    } else {
                        self.tree_open.insert(path.clone());
                    }
                } else {
                    self.actions.push(Action::Go(Place::Files(path.clone())));
                    if has_children {
                        self.tree_open.insert(path.clone());
                    }
                }
            }
            resp.on_hover_cursor(egui::CursorIcon::PointingHand);
            self.drop_spot(ui, rect, DropAt::Folder(path.clone()));
        }
        count
    }

    // ───────────────────────── the top bar ─────────────────────────

    fn topbar(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            // The side list folds away at any width: in a small window it lies over the page until something
            // is chosen; in a wide one it stays as the person left it.
            let side_shown = if self.tiny { self.side_open } else { self.settings.side };
            if icon_button(ui, Icon::Menu, if side_shown { t("Hide the sidebar") } else { t("Show the sidebar") }, &pal, self.tiny && self.side_open, true).clicked() {
                if self.tiny {
                    self.side_open = !self.side_open;
                } else {
                    self.settings.side = !self.settings.side;
                    self.save_settings();
                }
            }
            // With the side list away, its "New" is here.
            let may = self.may();
            if !self.tiny && !self.settings.side && self.place != Place::Remote && self.writable() && (may.upload || may.pad) {
                let new = icon_button(ui, Icon::Plus, t("New"), &pal, false, true);
                egui::Popup::menu(&new).show(|ui| self.new_menu(ui));
            }
            if (self.tiny || !self.settings.side || self.settings.side_hidden.contains(fileflop_shared::start::PADS)) && self.may().pad && icon_button(ui, Icon::Pencil, t("Scratchpad"), &pal, self.place == Place::Pads, true).clicked() {
                self.actions.push(Action::Go(Place::Pads));
            }
            if icon_button(ui, Icon::Left, t("Back"), &pal, false, self.can_back()).clicked() {
                self.actions.push(Action::Back);
            }
            // (A phone's window has no room for it; the browser's own button does the same.)
            if !self.tiny && icon_button(ui, Icon::Right, t("Forward"), &pal, false, self.can_forward()).clicked() {
                self.actions.push(Action::Forward);
            }
            if icon_button(ui, Icon::Up, t("Up to the folder this is in"), &pal, false, self.parent_place().is_some()).clicked() {
                self.actions.push(Action::Up);
            }
            ui.add_space(10.0);

            // The buttons at the right first, then the search box in the middle of the bar, then the path in what is
            // left before it. Zoom and the person's name are in the bar when there is room; otherwise the zoom goes
            // into the themes' panel and the chip is just the letter.
            let bar = ui.max_rect();
            let start = ui.cursor().min.x;
            let room = bar.max.x - start;
            let sort_width = text_width(ui.painter(), t("Sort"), font(13.5)) + 46.0;
            let views_width = if self.narrow { 36.0 } else { 108.0 };
            // Sort, tiles or list and the details panel belong to lists of files: not shown where there is none.
            let tools = !matches!(self.place, Place::Pads | Place::Settings) && !self.nothing_to_browse();
            let fixed = 36.0 + 8.0 + if tools { 36.0 + views_width + 8.0 + sort_width + 8.0 } else { 0.0 };
            let full_extra = self.chip_width(ui, true) + Self::ZOOM_BUTTONS_WIDTH + 14.0;
            let crumbs_least = 220.0;
            let full = !self.narrow && room - fixed - full_extra - 120.0 >= crumbs_least;

            let whole = Rect::from_min_max(Pos2::new(start, bar.min.y), bar.max);
            let right = ui.scope_builder(egui::UiBuilder::new().max_rect(whole).layout(Layout::right_to_left(Align::Center)), |ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                self.person_chip(ui, full);
                // (On a phone the themes are in My settings only.)
                if !self.tiny {
                let palette = icon_button(ui, Icon::Palette, if full { t("Themes") } else { t("Themes and zoom") }, &pal, false, true);
                egui::Popup::menu(&palette).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
                    let room = ui.ctx().content_rect();
                    ui.set_width((room.width() - 40.0).min(372.0));
                    egui::ScrollArea::vertical().max_height((room.height() - 110.0).max(160.0)).show(ui, |ui| {
                        ui.add_space(4.0);
                        self.looks(ui, !full);
                    });
                });
                }
                if full {
                    self.zoom_buttons(ui);
                    ui.add_space(6.0);
                }
                if tools {
                // (In a wide window the details button is in the line above the files, beside the panel it shows.)
                if self.narrow {
                    self.details_button(ui);
                }
                // List, tiles or columns. Columns are for folders: elsewhere (search, Recent, a collection…)
                // the list stands in for them, and the choice is kept for the next folder.
                let in_folder = matches!(self.place, Place::Files(_));
                let chosen = self.settings.view();
                let shown = if chosen == FilesView::Columns && !in_folder { FilesView::List } else { chosen };
                let views = [(FilesView::Columns, Icon::Columns, t("Columns"), t("Show as columns")), (FilesView::Tiles, Icon::Grid, t("Tiles"), t("Show as tiles")), (FilesView::List, Icon::List, t("List"), t("Show as a list"))];
                if self.narrow {
                    // (One button for the three, so the title keeps its room.)
                    let icon = views.iter().find(|v| v.0 == shown).map(|v| v.1).unwrap_or(Icon::List);
                    let b = icon_button(ui, icon, t("How the files are shown"), &pal, false, true);
                    egui::Popup::menu(&b).show(|ui| {
                        ui.set_width(170.0);
                        ui.spacing_mut().item_spacing.y = 1.0;
                        for (view, _, label, _) in views.iter().rev() {
                            if menu_check(ui, shown == *view, label, &pal) && shown != *view {
                                self.settings.set_view(*view);
                                self.save_settings();
                            }
                        }
                    });
                } else {
                    for (view, icon, _, tip) in views {
                        let here = view != FilesView::Columns || in_folder;
                        let tip = if here { tip } else { t("Columns are for folders") };
                        // (The one lit is a no-op: a list standing in for columns keeps the columns chosen.)
                        if icon_button(ui, icon, tip, &pal, shown == view, here).clicked() && shown != view {
                            self.settings.set_view(view);
                            self.save_settings();
                        }
                    }
                }
                ui.add_space(4.0);
                let sort = if self.tiny { icon_button(ui, Icon::Down, t("Sort"), &pal, false, true) } else { soft_button(ui, t("Sort"), Some(Icon::Down), &pal, false) };
                egui::Popup::menu(&sort).show(|ui| {
                    ui.set_width(230.0);
                    ui.spacing_mut().item_spacing.y = 1.0;
                    let mut changed = false;
                    for (key, label) in [(SortKey::Name, t("By name")), (SortKey::Modified, t("By date changed")), (SortKey::Size, t("By size")), (SortKey::Kind, t("By type")), (SortKey::Rating, t("By rating")), (SortKey::Created, t("By date created")), (SortKey::Ending, t("By ending"))] {
                        if menu_check(ui, self.settings.sort_key == key, label, &pal) {
                            self.settings.sort_key = key;
                            changed = true;
                        }
                    }
                    menu_line(ui, &pal);
                    if menu_check(ui, self.settings.sort_ascending, t("A to Z, small or old first"), &pal) {
                        self.settings.sort_ascending = true;
                        changed = true;
                    }
                    if menu_check(ui, !self.settings.sort_ascending, t("Z to A, big or new first"), &pal) {
                        self.settings.sort_ascending = false;
                        changed = true;
                    }
                    menu_line(ui, &pal);
                    // A filter: only what is rated at least this much.
                    let (row, _) = ui.allocate_exact_size(egui::vec2(210.0, 30.0), Sense::hover());
                    let words = t("Only rated");
                    ui.painter().text(Pos2::new(row.min.x + 10.0, row.center().y), Align2::LEFT_CENTER, words, font(13.5), pal.text);
                    // (Longer words in another language push the marks along.)
                    let at = (text_width(ui.painter(), words, font(13.5)) + 22.0).max(96.0);
                    let marks = Rect::from_min_max(Pos2::new(row.min.x + at, row.min.y), row.max);
                    let least = ui.scope_builder(egui::UiBuilder::new().max_rect(marks).layout(Layout::left_to_right(Align::Center)), |ui| rating_marks(ui, self.min_rating, &pal, true)).inner;
                    ui.add_space(4.0);
                    if changed {
                        self.save_settings();
                        self.refresh_items();
                    }
                    if let Some(n) = least {
                        self.set_min_rating(n);
                    }
                });
                }
            });
            let end = right.response.rect.min.x - 10.0;

            // The path takes what it needs (measured when it was last drawn) before the box is made smaller than it
            // likes; a path longer than that is folded, and pushes the box off the middle.
            let mut path_end = end;
            if !self.nothing_to_browse() {
                let path_wants = if self.tiny && tools { 0.0 } else { ui.ctx().data(|d| d.get_temp::<f32>(egui::Id::unique(CRUMBS_WANT))).unwrap_or(crumbs_least) + 12.0 };
                let room = (end - start).max(0.0);
                let width = (room - path_wants).clamp(if self.narrow { 64.0 } else { SEARCH_LEAST }, SEARCH_WIDE).min(room);
                let left = (bar.center().x - width / 2.0).max(start + path_wants.min(room - width)).min(end - width);
                path_end = left - 10.0;
                let rect = Rect::from_min_max(Pos2::new(left, bar.center().y - 17.0), Pos2::new(left + width, bar.center().y + 17.0));
                let edit = egui::TextEdit::singleline(&mut self.search)
                    .hint_text(RichText::new(t("Search anything")).color(pal.faint))
                    .desired_width(width)
                    .margin(Margin { left: 32, right: 8, top: 7, bottom: 7 });
                let r = ui.put(rect, edit);
                icons::draw(ui.painter(), Rect::from_min_size(Pos2::new(r.rect.min.x + 9.0, r.rect.center().y - 8.0), egui::vec2(16.0, 16.0)), Icon::Search, pal.faint);
                if self.focus_search {
                    r.request_focus();
                    self.focus_search = false;
                }
                if r.changed() {
                    if self.search.trim().is_empty() {
                        if self.place == Place::Search {
                            self.actions.push(Action::Back);
                        }
                    } else if self.place != Place::Search {
                        self.go(Place::Search);
                    } else {
                        self.refresh_items();
                        self.scroll_top = true;
                    }
                }
            }

            let path = Rect::from_min_max(whole.min, Pos2::new(path_end.max(start), bar.max.y));
            if path.width() > 40.0 {
                ui.scope_builder(egui::UiBuilder::new().max_rect(path).layout(Layout::left_to_right(Align::Center)), |ui| {
                    ui.set_clip_rect(path.intersect(ui.clip_rect()));
                    if !self.nothing_to_browse() {
                        self.crumbs(ui);
                    }
                });
            }
        });
    }

    /// The person's name, and what they may do.
    fn person_words(&self) -> (String, &'static str) {
        let name = self.user.as_ref().map(|u| u.shown_name().to_string()).unwrap_or_default();
        (name, if self.user.as_ref().is_some_and(|u| u.maintainer) { t("Maintainer") } else if self.is_admin() { t("Administrator") } else { t("Member") })
    }

    fn chip_width(&self, ui: &Ui, full: bool) -> f32 {
        if !full {
            return 36.0;
        }
        let (name, role) = self.person_words();
        let words = text_width(ui.painter(), &name, font(13.5)).min(CHIP_NAME_MAX).max(text_width(ui.painter(), role, font(11.5)));
        10.0 + words + 10.0 + 28.0 + 6.0
    }

    /// The chip at the right of the top bar: the person's name, under it what they may do, and the round
    /// letter; or (`full` false) only the letter. A click opens Settings and Sign out.
    fn person_chip(&mut self, ui: &mut Ui, full: bool) {
        let pal = self.pal;
        let (name, role) = self.person_words();
        let w = self.chip_width(ui, full);
        let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, 40.0), Sense::click());
        let open = egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&resp));
        if open || resp.hovered() {
            ui.painter().rect_filled(rect, CornerRadius::same(20), pal.hover);
        }
        let dot = Pos2::new(rect.max.x - 6.0 - 14.0, rect.center().y);
        ui.painter().circle_filled(dot, 14.0, pal.accent_soft);
        ui.painter().text(dot, Align2::CENTER_CENTER, name.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default(), font(13.5), pal.accent);
        if full {
            let width = rect.width() - 54.0;
            let g = elided(ui.painter(), &name, font(13.5), pal.text, width);
            ui.painter().galley(Pos2::new(rect.min.x + 10.0, rect.center().y - g.size().y + 1.0), g, pal.text);
            let g = elided(ui.painter(), role, font(11.5), pal.subtle, width);
            ui.painter().galley(Pos2::new(rect.min.x + 10.0, rect.center().y + 1.0), g, pal.subtle);
        }
        let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
        let resp = if full { resp } else { resp.on_hover_text(tf("{name} ({role})", &[("name", &name), ("role", &role)])) };
        egui::Popup::menu(&resp).align(egui::RectAlign::BOTTOM_END).show(|ui| {
            ui.set_width(210.0);
            ui.spacing_mut().item_spacing.y = 1.0;
            if !full {
                // Only the letter is in the bar: say who it is here.
                ui.horizontal(|ui| {
                    ui.add_space(8.0);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        ui.add(egui::Label::new(RichText::new(&name).font(font(13.5)).color(pal.text)).truncate());
                        ui.label(RichText::new(role).font(font(11.5)).color(pal.subtle));
                    });
                });
                ui.add_space(2.0);
                menu_line(ui, &pal);
            }
            if menu_row(ui, Icon::Gear, t("My settings"), &pal, false) {
                self.actions.push(Action::Go(Place::Settings));
            }
            // The languages, each in its own words: one click away.
            self.lang_menu_rows(ui);
            menu_line(ui, &pal);
            if menu_row(ui, Icon::Exit, t("Sign out"), &pal, false) {
                self.actions.push(Action::SignOut);
            }
        });
    }

    fn crumbs(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        ui.spacing_mut().item_spacing.x = 2.0;
        // (Where each part of the path was drawn, so things can be dropped onto it.)
        let drawn: std::cell::RefCell<Vec<Rect>> = Default::default();
        // The last part opens the menu of what is shown (when it has one): it carries a small arrow.
        let has_menu = matches!(self.place, Place::Files(_) | Place::Photos | Place::Recent | Place::Starred | Place::Search | Place::Collection(_));
        let arrow = if has_menu { MENU_ARROW } else { 0.0 };
        let last_resp: std::cell::RefCell<Option<egui::Response>> = Default::default();
        let crumb = |ui: &mut Ui, label: &str, last: bool| -> bool {
            let f = font(if last { 16.5 } else { 15.0 });
            let extra = if last { arrow } else { 0.0 };
            // (Cut with "…" when even the folded path is wider than its room.)
            let w = text_width(ui.painter(), label, f.clone()).min(260.0).min(ui.available_width() - 16.0 - extra).max(12.0);
            let (rect, resp) = ui.allocate_exact_size(egui::vec2(w + 14.0 + extra, 30.0), Sense::click());
            drawn.borrow_mut().push(rect);
            if resp.hovered() && (!last || has_menu) {
                ui.painter().rect_filled(rect, CornerRadius::same(7), pal.hover);
            }
            let g = elided(ui.painter(), label, f, if last { pal.text } else { pal.subtle }, w);
            ui.painter().galley(Pos2::new(rect.min.x + 7.0, rect.center().y - g.size().y / 2.0), g, pal.text);
            if last && has_menu {
                let a = Rect::from_min_size(Pos2::new(rect.max.x - 7.0 - 12.0, rect.center().y - 6.0), egui::vec2(12.0, 12.0));
                icons::draw(ui.painter(), a, Icon::Down, pal.faint);
                *last_resp.borrow_mut() = Some(resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(t("What can be done here")));
                return false;
            }
            !last && resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
        };
        match self.place.clone() {
            Place::Files(dir) => {
                let rel = model::rel(&self.home, &dir);
                let parts: Vec<&str> = rel.split('/').filter(|s| !s.is_empty()).collect();
                let top = self.root_name();
                // When the path is wider than its room, the folders after the top one are folded into "…",
                // from the left, so the folder being shown stays readable.
                let width = |label: &str, last: bool| text_width(ui.painter(), label, font(if last { 16.5 } else { 15.0 })).min(260.0) + 14.0 + 2.0 + if last { arrow } else { 0.0 };
                let step = 14.0 + 2.0;
                let ellipsis = width("…", false) + step;
                let natural = width(&top, parts.is_empty()) + parts.iter().enumerate().map(|(i, p)| step + width(p, i + 1 == parts.len())).sum::<f32>();
                ui.ctx().data_mut(|d| d.insert_temp(egui::Id::unique(CRUMBS_WANT), natural));
                let room = ui.available_width();
                let mut folded = 0;
                let mut shown = natural;
                while shown > room && folded + 1 < parts.len() {
                    shown -= step + width(parts[folded], false);
                    if folded == 0 {
                        shown += ellipsis;
                    }
                    folded += 1;
                }
                if crumb(ui, &top, parts.is_empty()) {
                    self.actions.push(Action::Go(Place::Files(self.home.clone())));
                }
                let mut path = self.home.clone();
                let mut folders = vec![path.clone()];
                for part in &parts[..folded] {
                    path.push(part);
                }
                if folded > 0 {
                    folders.push(path.clone());
                    let (r, _) = ui.allocate_exact_size(egui::vec2(14.0, 30.0), Sense::hover());
                    icons::draw(ui.painter(), r.shrink2(egui::vec2(1.0, 9.0)), Icon::Right, pal.faint);
                    if crumb(ui, "…", false) {
                        self.actions.push(Action::Go(Place::Files(path.clone())));
                    }
                }
                for (i, part) in parts.iter().enumerate().skip(folded) {
                    path.push(part);
                    folders.push(path.clone());
                    let (r, _) = ui.allocate_exact_size(egui::vec2(14.0, 30.0), Sense::hover());
                    icons::draw(ui.painter(), r.shrink2(egui::vec2(1.0, 9.0)), Icon::Right, pal.faint);
                    if crumb(ui, part, i + 1 == parts.len()) {
                        self.actions.push(Action::Go(Place::Files(path.clone())));
                    }
                }
                // The folders above the one being shown take what is dropped on them.
                let rects = drawn.borrow().clone();
                for (rect, folder) in rects.into_iter().zip(folders).rev().skip(1) {
                    self.drop_spot(ui, rect, DropAt::Folder(folder));
                }
            }
            Place::Remote => {
                let (name, path) = self.remote.as_ref().map(|r| (r.mount.name.clone(), r.path.clone())).unwrap_or_default();
                let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
                if crumb(ui, &name, parts.is_empty()) && !parts.is_empty() {
                    self.remote_go(String::new());
                }
                for (i, part) in parts.iter().enumerate() {
                    let (r, _) = ui.allocate_exact_size(egui::vec2(14.0, 30.0), Sense::hover());
                    icons::draw(ui.painter(), r.shrink2(egui::vec2(1.0, 9.0)), Icon::Right, pal.faint);
                    if crumb(ui, part, i + 1 == parts.len()) && i + 1 != parts.len() {
                        self.remote_go(parts[..=i].join("/"));
                    }
                }
            }
            Place::Collection(_) => {
                // (In a folder of a collection someone shared: the folders on the way, from the collection; those
                // at the left folded into "…" when they don't fit, as for a folder.)
                let mut parts = vec![(self.collection_name(), self.shown_collection().unwrap_or_default().to_string())];
                parts.extend(self.collection_trail());
                let width = |label: &str, last: bool| text_width(ui.painter(), label, font(if last { 16.5 } else { 15.0 })).min(260.0) + 14.0 + 2.0 + if last { arrow } else { 0.0 };
                let step = 14.0 + 2.0;
                let mut shown: f32 = parts.iter().enumerate().map(|(i, (p, _))| width(p, i + 1 == parts.len())).sum::<f32>() + step * (parts.len() - 1) as f32;
                let room = ui.available_width();
                let mut folded = 0;
                while shown > room && folded + 1 < parts.len() {
                    shown -= step + width(&parts[folded].0, false);
                    if folded == 0 {
                        shown += width("…", false) + step;
                    }
                    folded += 1;
                }
                // (So narrow that even the last one is cut: only it; Back and Up lead up.)
                let only_last = folded > 0 && shown > room;
                if folded > 0 && !only_last && crumb(ui, "…", false) {
                    self.actions.push(Action::Go(Place::Collection(parts[folded - 1].1.clone())));
                }
                for (i, (part, key)) in parts.iter().enumerate().skip(folded) {
                    if i > 0 && !only_last {
                        let (r, _) = ui.allocate_exact_size(egui::vec2(14.0, 30.0), Sense::hover());
                        icons::draw(ui.painter(), r.shrink2(egui::vec2(1.0, 9.0)), Icon::Right, pal.faint);
                    }
                    if crumb(ui, part, i + 1 == parts.len()) {
                        self.actions.push(Action::Go(Place::Collection(key.clone())));
                    }
                }
            }
            other => {
                let title = match other {
                    Place::Remote => "",
                    Place::Photos => t("Photos"),
                    Place::Recent => t("Recent"),
                    Place::Starred => t("Starred"),
                    Place::Shared => t("Shared by me"),
                    Place::Trash => t("Trash"),
                    Place::Search => t("Search"),
                    Place::Settings => t("My settings"),
                    Place::Panel => t("Control panel"),
                    Place::Pads if self.tiny => t("Pads"),
                    Place::Pads => t("Scratchpad"),
                    Place::Files(_) | Place::Collection(_) => "",
                };
                crumb(ui, title, true);
            }
        }
        if !matches!(self.place, Place::Files(_)) {
            let used = ui.min_rect().width();
            ui.ctx().data_mut(|d| d.insert_temp(egui::Id::unique(CRUMBS_WANT), used));
        }
        if let Some(resp) = last_resp.into_inner() {
            egui::Popup::menu(&resp).show(|ui| {
                ui.set_width(230.0);
                self.folder_menu(ui, true)
            });
        }
    }

    // ───────────────────────── the files ─────────────────────────

    fn browser(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        self.inside_tick(ui.ctx());
        let selected = self.selected();
        // A strip above the files: how many there are, or what can be done with the chosen ones.
        ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), 40.0), Layout::left_to_right(Align::Center), |ui| {
            if selected.is_empty() {
                let folders = self.folder_count();
                let files = self.items.len() - folders;
                let mut words = Vec::new();
                if folders > 0 {
                    words.push(tn(folders, "1 folder", "{n} folders"));
                }
                if files > 0 || folders == 0 {
                    words.push(tn(files, "1 file", "{n} files"));
                }
                let mut line = words.join(", ");
                if self.place == Place::Search {
                    line = tnf(self.items.len(), "1 result for \"{words}\"", "{n} results for \"{words}\"", &[("words", &self.search.trim())]);
                    if let Some(note) = self.inside_note() {
                        line.push_str(&format!("  ·  {note}"));
                    }
                }
                if self.place == Place::Starred {
                    if let Some(note) = self.starred_note() {
                        line.push_str(&format!("  ·  {note}"));
                    }
                }
                if self.min_rating > 0 {
                    let rated = if self.min_rating < 5 { tf("rated {n} or more", &[("n", &self.min_rating)]) } else { tf("rated {n}", &[("n", &self.min_rating)]) };
                    line.push_str(&format!("  ·  {rated}"));
                }
                if self.busy > 0 || (self.listing && matches!(self.place, Place::Files(_))) {
                    line.push_str(&format!("  ·  {}", t("Working…")));
                }
                ui.add_space(4.0);
                ui.label(RichText::new(line).font(font(13.0)).color(pal.subtle));
                let list_shown = !(self.settings.grid || self.place == Place::Photos || self.columns_shown()) && !self.items.is_empty();
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    if !self.narrow {
                        self.details_button(ui);
                    }
                    if icon_button(ui, Icon::Restore, t("Read again"), &pal, false, true).clicked() {
                        self.read_again();
                    }
                    if list_shown {
                        let b = icon_button(ui, Icon::Sliders, t("Columns in the list"), &pal, false, true);
                        egui::Popup::menu(&b).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).align(egui::RectAlign::BOTTOM_END).show(|ui| {
                            ui.set_width(220.0);
                            self.column_menu(ui)
                        });
                    }
                });
            } else {
                ui.spacing_mut().item_spacing.x = 4.0;
                if !self.narrow {
                    // The details button keeps its place at the right end while things are selected.
                    let row = ui.max_rect();
                    let at = Rect::from_min_max(Pos2::new(row.max.x - 40.0, row.min.y), row.max);
                    // (A child of its own: it takes no room from the row, whose buttons start at the left.)
                    let mut end = ui.new_child(egui::UiBuilder::new().max_rect(at).layout(Layout::right_to_left(Align::Center)));
                    self.details_button(&mut end);
                }
                if action_button(ui, Icon::Close, t("Clear the selection (Esc)"), &pal).clicked() {
                    self.selection.clear();
                }
                ui.label(RichText::new(tn(selected.len(), "1 selected", "{n} selected")).font(font(14.0)).color(pal.text));
                ui.add_space(10.0);
                let single = self.single().cloned();
                if self.shown_collection().is_some() {
                    // In a collection: looking, downloading, and the collections themselves.
                    if let Some(e) = &single {
                        if action_button(ui, Icon::Eye, if e.is_dir { t("Open (Enter)") } else { t("Look at it (Space)") }, &pal).clicked() {
                            self.actions.push(if e.is_dir { Action::Open(e.clone()) } else { Action::Preview(e.clone()) });
                        }
                    }
                    if self.may().download && action_button(ui, Icon::Download, t("Download"), &pal).clicked() {
                        self.actions.push(Action::SaveCopy(selected.to_vec()));
                    }
                    // (Someone else's collection: only looking and downloading.)
                    if self.lent_shown() {
                        return;
                    }
                    if action_button(ui, Icon::Stack, t("Add to collection…"), &pal).clicked() {
                        self.actions.push(Action::AskCollect(selected.to_vec()));
                    }
                    if action_button(ui, Icon::Minus, t("Take out of this collection"), &pal).clicked() {
                        self.actions.push(Action::TakeOut(selected.to_vec()));
                    }
                    return;
                }
                // (Starred things of another place are changed in their own folder: starred.rs.)
                let far = selected.iter().any(|p| self.elsewhere(p).is_some());
                let far_words = t("In another place: open its folder first (right-click, \"Go to its folder\")");
                if let Some(e) = &single {
                    if action_button(ui, Icon::Eye, if e.is_dir { t("Open (Enter)") } else { t("Look at it (Space)") }, &pal).clicked() {
                        self.actions.push(if e.is_dir { Action::Open(e.clone()) } else { Action::Preview(e.clone()) });
                    }
                    if let Some(editor) = self.editor_for(e) {
                        if soft_button(ui, t("Edit"), Some(Icon::Pencil), &pal, false).on_hover_text(tf("Edit in {editor} (opens in a new tab)", &[("editor", &editor.name)])).clicked() {
                            self.open_in_editor(e);
                        }
                    }
                    if self.may().links && self.may().download && action_button_if(ui, Icon::Link, if far { far_words } else { t("Sharing link…") }, &pal, !far).clicked() {
                        self.actions.push(Action::AskShare(e.path.clone()));
                    }
                    if action_button_if(ui, Icon::Pencil, if far { far_words } else { t("Rename… (F2)") }, &pal, !far).clicked() {
                        self.actions.push(Action::AskRename(e.path.clone()));
                    }
                }
                let all_starred = selected.iter().all(|p| self.starred(p));
                if action_button(ui, if all_starred { Icon::StarFull } else { Icon::Star }, if all_starred { t("Remove the star") } else { t("Star") }, &pal).clicked() {
                    self.actions.push(Action::Star(selected.to_vec()));
                }
                if action_button(ui, Icon::Stack, t("Add to collection…"), &pal).clicked() {
                    self.actions.push(Action::AskCollect(selected.to_vec()));
                }
                if self.may().download && action_button(ui, Icon::Download, t("Download"), &pal).clicked() {
                    self.actions.push(Action::SaveCopy(selected.to_vec()));
                }
                if action_button_if(ui, Icon::Move, if far { far_words } else { t("Move to…") }, &pal, !far).clicked() {
                    self.actions.push(Action::AskTarget(selected.to_vec(), false));
                }
                if action_button_if(ui, Icon::Zip, if far { far_words } else { t("Zip…") }, &pal, !far).clicked() {
                    self.actions.push(Action::AskZip(selected.to_vec()));
                }
                if action_button_if(ui, Icon::Trash, if far { far_words } else { t("Move to the trash (Delete)") }, &pal, !far).clicked() {
                    self.actions.push(Action::AskDelete(selected.to_vec()));
                }
            }
        });
        ui.add_space(4.0);

        // Clicking the empty space clears the selection; a right-click there offers "new".
        let area = ui.available_rect_before_wrap();
        let bg = ui.interact(area, ui.scope_id().with("files-bg"), Sense::click());
        if bg.clicked() {
            self.selection.clear();
        }
        // The open folder itself takes a drop on its empty space (after holding over a folder to open it,
        // say). It comes before the things inside, so a folder under the pointer wins.
        // (In columns, each column takes the drops into its own folder.)
        if let Place::Files(here) = &self.place {
            if !self.columns_shown() {
                let here = here.clone();
                self.drop_spot(ui, area, DropAt::Folder(here));
            }
        }
        if matches!(self.place, Place::Files(_)) {
            bg.context_menu(|ui| self.folder_menu(ui, false));
        }

        // (What the columns "Created", "Created by" and "Changed by" show, and sorting by when things were made.)
        self.about_ask();
        if self.columns_shown() {
            // (An empty folder still has the columns before it.)
            self.columns_view(ui);
        } else if self.items.is_empty() {
            self.page_reaches(0.0);
            self.empty_state(ui);
        } else if self.settings.grid || self.place == Place::Photos {
            self.grid(ui);
        } else {
            self.list(ui);
        }
    }

    /// The menu of the folder (or place) being shown: on its empty space with a right-click, and
    /// (`from_path`, with a little more) on the last part of the path in the top bar.
    fn folder_menu(&mut self, ui: &mut Ui, from_path: bool) {
        let pal = self.pal;
        ui.spacing_mut().item_spacing.y = 1.0;
        let folder = match &self.place {
            Place::Files(d) => Some(d.clone()),
            _ => None,
        };
        let may = self.may();
        if folder.is_some() && self.writable() && (may.upload || may.pad) {
            if may.upload && menu_row(ui, Icon::FolderPlus, t("New folder"), &pal, false) {
                self.dialog = Some(Dialog::NewFolder { name: t("New folder").into() });
            }
            if may.upload && menu_row(ui, Icon::File, t("New text file"), &pal, false) {
                self.dialog = Some(Dialog::NewFile { name: t("New file.txt").into() });
            }
            if may.upload && menu_row(ui, Icon::File, t("New Markdown file"), &pal, false) {
                self.dialog = Some(Dialog::NewFile { name: t("New file.md").into() });
            }
            if may.pad && menu_row(ui, Icon::Pencil, t("New pad"), &pal, false) {
                self.pad_new("", "");
            }
            if may.upload && menu_row(ui, Icon::Upload, t("Add files…"), &pal, false) {
                self.actions.push(Action::AddFiles);
            }
            if may.upload && self.features().folder_uploads && menu_row(ui, Icon::Folder, t("Add a folder…"), &pal, false) {
                self.choose_folder_upload();
            }
            menu_line(ui, &pal);
        }
        if from_path {
            self.collection_menu(ui);
        }
        if !self.items.is_empty() && menu_row(ui, Icon::Check, t("Select everything"), &pal, false) {
            *self.selection = self.items.iter().map(|e| e.path.clone()).collect();
        }
        if from_path {
            if let Some(d) = folder.clone().filter(|d| *d != self.home && may.links && may.download) {
                if menu_row(ui, Icon::Link, t("Sharing link…"), &pal, false) {
                    self.actions.push(Action::AskShare(d));
                }
            }
            if folder.is_some() && menu_row(ui, Icon::Info, t("Details of this folder"), &pal, false) {
                // With nothing selected, the details panel tells about the folder itself.
                self.selection.clear();
                self.detail = None;
                if self.narrow {
                    self.details_open = true;
                } else if !self.settings.details {
                    self.settings.details = true;
                    self.save_settings();
                }
            }
        }
        menu_line(ui, &pal);
        if menu_row(ui, Icon::Restore, t("Read again"), &pal, false) {
            self.read_again();
        }
    }

    /// Asks the server again for what is shown (it comes by itself too; this is for when someone wants to be sure).
    fn read_again(&mut self) {
        self.index_again_now();
        self.reload();
        self.toast(t("Read again"));
    }

    /// The (i) button: when the details panel on the right shows. In a small window it opens and closes it.
    fn details_button(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let shown = if self.narrow { self.details_open } else { self.settings.details };
        let info = icon_button(ui, Icon::Info, if self.narrow { if shown { t("Hide details") } else { t("Show details") } } else { t("Details panel") }, &pal, shown, true);
        if self.narrow {
            if info.clicked() {
                self.details_open = !self.details_open;
            }
            return;
        }
        // Always, only for what is selected, or never.
        let now = (self.settings.details, self.settings.details_auto);
        let mut pick = None;
        egui::Popup::menu(&info).align(egui::RectAlign::BOTTOM_END).show(|ui| {
            ui.set_width(250.0);
            if menu_choice(ui, now == (true, true), t("Only when something is selected"), &pal) {
                pick = Some((true, true));
            }
            if menu_choice(ui, now == (true, false), t("Always show details"), &pal) {
                pick = Some((true, false));
            }
            if menu_choice(ui, !now.0, t("Hide details"), &pal) {
                pick = Some((false, now.1));
            }
        });
        if let Some((details, auto)) = pick {
            self.settings.details = details;
            self.settings.details_auto = auto;
            self.save_settings();
        }
    }

    /// Which columns the list shows: switched on and off here, kept with the person's choices.
    fn column_menu(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        ui.spacing_mut().item_spacing.y = 1.0;
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            ui.add_space(8.0);
            caption(ui, t("Columns in the list"), &pal);
        });
        ui.add_space(2.0);
        let s = &mut self.settings;
        let mut changed = false;
        for (label, on) in [
            (t("Size"), &mut s.col_size),
            (t("Type"), &mut s.col_kind),
            (t("Ending"), &mut s.col_ending),
            (t("Rating"), &mut s.col_rating),
            (t("Changed"), &mut s.col_changed),
            (t("Created"), &mut s.col_created),
            (t("Created by"), &mut s.col_made_by),
            (t("Changed by"), &mut s.col_changed_by),
            (t("Tags"), &mut s.col_tags),
        ] {
            if menu_toggle(ui, *on, label, &pal) {
                *on = !*on;
                changed = true;
            }
        }
        if changed {
            self.save_settings();
        }
        self.field_column_menu(ui, menu_toggle);
        let left_out = ui.ctx().data(|d| d.get_temp::<String>(egui::Id::unique(LEFT_OUT))).unwrap_or_default();
        let note = if left_out.is_empty() { t("Without the type, the name gets a small badge with the ending.").to_string() } else { tf("Too narrow now for: {columns}. They come back in a wider window.", &[("columns", &left_out)]) };
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.add_space(8.0);
            ui.set_max_width(200.0);
            ui.add(egui::Label::new(RichText::new(note).font(font(12.0)).color(pal.subtle)).wrap());
        });
        ui.add_space(4.0);
    }

    fn empty_state(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let (title, line, icon) = match &self.place {
            Place::Files(_) if self.listing => (t("Opening…"), "", Icon::Folder),
            Place::Files(_) if !self.may().upload || !self.writable() => (t("This folder is empty"), "", Icon::Folder),
            Place::Files(_) => (t("This folder is empty"), t("Drop files here, or press New to add some."), Icon::Folder),
            Place::Photos if !self.index_ready => (t("Looking for pictures…"), "", Icon::Picture),
            Place::Photos => (t("No pictures yet"), t("Pictures from all your folders show up here."), Icon::Picture),
            Place::Recent => (t("Nothing yet"), t("The files you changed last show up here."), Icon::Clock),
            Place::Starred => (t("No stars yet"), t("Star the things you want to keep close at hand."), Icon::Star),
            Place::Search if !self.index_ready => (t("Searching…"), "", Icon::Search),
            Place::Search => (t("Nothing found"), t("Try other words, or part of a name."), Icon::Search),
            Place::Collection(_) => {
                let (title, line) = self.collection_empty();
                (title, line, Icon::Stack)
            }
            _ => (t("Nothing here"), "", Icon::File),
        };
        let rect = ui.available_rect_before_wrap();
        let c = Pos2::new(rect.center().x, rect.min.y + (rect.height() * 0.38).max(90.0));
        let p = ui.painter();
        p.circle_filled(c, 46.0, pal.card);
        p.circle_stroke(c, 46.0, Stroke::new(1.0, pal.border));
        icons::draw(p, Rect::from_center_size(c, egui::vec2(40.0, 40.0)), icon, pal.accent);
        p.text(c + egui::vec2(0.0, 72.0), Align2::CENTER_CENTER, title, font(17.0), pal.text);
        p.text(c + egui::vec2(0.0, 98.0), Align2::CENTER_CENTER, line, font(13.5), pal.subtle);
    }

    fn grid(&mut self, ui: &mut Ui) {
        let avail = ui.available_width() - 8.0;
        let cols = (((avail + TILE_GAP) / (TILE_MIN_WIDTH + TILE_GAP)).floor() as usize).max(1);
        let tile_w = ((avail - TILE_GAP * (cols as f32 - 1.0)) / cols as f32).floor();
        let thumb_h = (tile_w * 0.7).round();
        let tile_h = thumb_h + 52.0;
        let rows = self.items.len().div_ceil(cols);
        ui.spacing_mut().item_spacing.y = TILE_GAP;
        let mut sa = ScrollArea::vertical().id_salt("grid").auto_shrink([false, false]);
        if self.scroll_top {
            sa = sa.vertical_scroll_offset(0.0);
            self.scroll_top = false;
        }
        let ticking = !self.selected().is_empty();
        let now = model::now();
        let out = sa.show_rows(ui, tile_h, rows, |ui, range| {
            for row in range {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = TILE_GAP;
                    let end = ((row + 1) * cols).min(self.items.len());
                    for i in row * cols..end {
                        let e = self.items[i].clone();
                        self.tile(ui, &e, egui::vec2(tile_w, tile_h), thumb_h, ticking, now);
                    }
                });
            }
            ui.add_space(6.0);
        });
        self.page_scrolls(&out);
    }

    fn tile(&mut self, ui: &mut Ui, e: &Entry, size: egui::Vec2, thumb_h: f32, ticking: bool, now: u64) {
        let pal = self.pal;
        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
        // (An id of its own: one by its turn changes when the details open beside it, and the menu would close.)
        let resp = ui.interact(rect, ui.scope_id().with(("item", &e.path)), Sense::click_and_drag());
        let thumb = Rect::from_min_size(rect.min + egui::vec2(7.0, 7.0), egui::vec2(size.x - 14.0, thumb_h - 7.0));
        // The tick box in the picture's corner sits on top of the tile, so its click is its own.
        let tick_rect = Rect::from_min_size(thumb.min, egui::vec2(32.0, 32.0));
        let tick = ui.interact(tick_rect, ui.scope_id().with(("tick", &e.path)), Sense::click());
        if ui.is_rect_visible(rect) {
            let selected = self.selection.contains(&e.path);
            let over = resp.hovered() || tick.hovered();
            let p = ui.painter().clone();
            let fill = if selected { pal.accent_soft } else if over { pal.hover } else { pal.card };
            p.rect(rect, CornerRadius::same(13), fill, Stroke::new(if selected { 1.5 } else { 1.0 }, if selected { pal.accent } else { pal.border }), StrokeKind::Inside);
            let well = if pal.dark { Color32::from_rgb(17, 19, 26) } else { Color32::from_rgb(241, 243, 249) };
            p.rect_filled(thumb, CornerRadius::same(9), well);
            match self.thumbs.get(e) {
                Some(tex) => {
                    let cover = matches!(e.kind, Kind::Image | Kind::ImageExtra | Kind::Video);
                    paint_texture(ui, &tex, if cover { thumb } else { thumb.shrink(8.0) }, cover, 9);
                }
                None => match self.thumbs.head(e) {
                    Some(lines) => text_head(&p, thumb.shrink2(egui::vec2(thumb.width() * 0.1, 7.0)), &lines, &pal),
                    None => {
                        let art = Rect::from_center_size(thumb.center(), egui::vec2(thumb.height() * 0.62, thumb.height() * 0.62));
                        if e.is_dir {
                            theme::folder_art(&p, art, &pal);
                        } else {
                            theme::file_art(&p, art, e.kind, &model::ext_of(&e.name), &pal);
                        }
                    }
                },
            }
            if over || selected || ticking {
                let b = Rect::from_center_size(tick_rect.center(), egui::vec2(18.0, 18.0));
                p.rect_filled(b.expand(3.0), CornerRadius::same(6), Color32::from_black_alpha(90));
                tick_box(&p, b, if selected { Tick::All } else { Tick::None }, &pal);
            }
            let lately = !e.is_dir && model::changed_lately(e.modified, now);
            let name_w = size.x - 22.0 - if lately { LATELY_WIDTH + 6.0 } else { 0.0 };
            let name = elided(&p, &e.name, font(13.5), pal.text, name_w);
            let name_pos = Pos2::new(rect.min.x + 11.0, thumb.max.y + 8.0);
            if lately {
                lately_mark(&p, name_pos.x + name.size().x + 6.0, name_pos.y + name.size().y / 2.0, &pal);
            }
            p.galley(name_pos, name, pal.text);
            let sub = match self.collection_item(&e.path) {
                // In a collection: where it is (not told in one someone shared).
                Some(i) if !i.place.is_empty() => i.place.clone(),
                // Starred in several places: where it is.
                None if self.place == Place::Starred && self.starred_from_elsewhere() => self.where_words(&e.path),
                // Found inside: the line.
                None if self.found_line(&e.path).is_some() => self.found_line(&e.path).unwrap_or_default(),
                _ if e.is_dir => model::human_time(e.modified),
                _ => format!("{} · {}", model::human_size(e.size), model::human_time(e.modified)),
            };
            let sub = elided(&p, &sub, font(11.5), pal.subtle, size.x - 22.0);
            p.galley(Pos2::new(rect.min.x + 11.0, thumb.max.y + 27.0), sub, pal.subtle);
            // Marks: a star, and a link when it's shared.
            let rel = self.rel(&e.path);
            let mut x = thumb.max.x - 15.0;
            if self.meta.stars.contains(&rel) || self.elsewhere(&e.path).is_some() {
                let c = Pos2::new(x, thumb.min.y + 15.0);
                p.circle_filled(c, 11.0, Color32::from_black_alpha(150));
                icons::draw(&p, Rect::from_center_size(c, egui::vec2(13.0, 13.0)), Icon::StarFull, pal.star);
                x -= 26.0;
            }
            if self.meta.link_for(&rel).is_some() {
                let c = Pos2::new(x, thumb.min.y + 15.0);
                p.circle_filled(c, 11.0, Color32::from_black_alpha(150));
                icons::draw(&p, Rect::from_center_size(c, egui::vec2(13.0, 13.0)), Icon::Link, Color32::WHITE);
                x -= 26.0;
            }
            let others = if e.is_dir { Vec::new() } else { self.others_here(&e.path) };
            if !others.is_empty() {
                let c = Pos2::new(x, thumb.min.y + 15.0);
                p.circle_filled(c, 11.0, Color32::from_black_alpha(150));
                crate::opens::mark(ui, &p, Rect::from_center_size(c, egui::vec2(13.0, 13.0)), &others, &e.path, &Pal { subtle: Color32::WHITE, good: Color32::from_rgb(134, 239, 172), ..pal });
                x -= 26.0;
            }
            let said = self.comment_count(&e.path);
            if said > 0 {
                let mw = crate::comments::mark_width(&p, said);
                crate::comments::count_mark(&p, x + 11.0 - mw, thumb.min.y + 15.0, said, &pal, true);
            }
        }
        self.tick_clicks(&tick, e);
        self.item_clicks(ui, &resp, e);
    }

    /// A tick box takes a click for itself (into or out of the selection); a right-click on it is the
    /// item's own, as anywhere else on the row or tile.
    fn tick_clicks(&mut self, tick: &egui::Response, e: &Entry) {
        let tip = if self.selection.contains(&e.path) { t("Take out of the selection") } else { t("Add to the selection") };
        let tick = tick.clone().on_hover_text(tip);
        if tick.clicked() {
            self.toggle(&e.path);
        }
        if tick.secondary_clicked() {
            self.context_select(&e.path);
        }
        tick.context_menu(|ui| self.item_menu(ui, e));
    }

    fn item_clicks(&mut self, ui: &mut Ui, resp: &egui::Response, e: &Entry) {
        if resp.drag_started_by(egui::PointerButton::Primary) {
            self.start_drag(e);
        }
        // (Not a folder of another place on the Starred page: things are moved in their own place.)
        if e.is_dir && self.elsewhere(&e.path).is_none() {
            self.drop_spot(ui, resp.rect, DropAt::Folder(e.path.clone()));
        }
        if resp.double_clicked() {
            self.actions.push(Action::Open(e.clone()));
        } else if resp.clicked() {
            let m = ui.input(|i| i.modifiers);
            self.click(&e.path, m);
        }
        if resp.secondary_clicked() {
            self.context_select(&e.path);
        }
        resp.context_menu(|ui| self.item_menu(ui, e));
    }

    /// The right-click menu of a file or folder (or of the whole selection).
    pub(crate) fn item_menu(&mut self, ui: &mut Ui, e: &Entry) {
        let pal = self.pal;
        ui.spacing_mut().item_spacing.y = 1.0;
        let mut paths = self.selected().to_vec();
        if !paths.contains(&e.path) {
            paths = vec![e.path.clone()];
        }
        let one = paths.len() == 1;
        if let Some(item) = self.elsewhere(&e.path).cloned() {
            return self.starred_menu(ui, e, &item, paths);
        }
        if self.lent_shown() {
            return self.lent_item_menu(ui, e, paths);
        }
        if let Some(item) = self.collection_item(&e.path).cloned() {
            // A thing of the collection being shown: looked at here, changed where it is.
            if one {
                if e.is_dir {
                    if menu_row(ui, Icon::Folder, t("Open"), &pal, false) {
                        self.actions.push(Action::Open(e.clone()));
                    }
                } else {
                    if self.may_look(e) && menu_row(ui, Icon::Eye, t("Look at it"), &pal, false) {
                        self.actions.push(Action::Preview(e.clone()));
                    }
                    if self.may_tab(e) && menu_row(ui, Icon::Open, t("Open in a new tab"), &pal, false) {
                        self.actions.push(Action::OpenOutside(e.path.clone()));
                    }
                    self.edit_menu_row(ui, e);
                }
                if menu_row(ui, Icon::Folder, t("Go to its folder"), &pal, false) {
                    let parent = Path::new(&item.path).parent().map(|p| p.to_string_lossy().to_string()).unwrap_or_else(|| "/".into());
                    self.go_where(&item.root, &parent);
                }
                menu_line(ui, &pal);
            }
            if self.may().download && menu_row(ui, Icon::Download, t("Download"), &pal, false) {
                self.actions.push(Action::SaveCopy(paths.clone()));
            }
            if self.may().download && menu_row(ui, Icon::Lock, t("Download encrypted…"), &pal, false) {
                self.actions.push(Action::SaveEncrypted(paths.clone()));
            }
            if menu_row(ui, Icon::Stack, t("Add to collection…"), &pal, false) {
                self.actions.push(Action::AskCollect(paths.clone()));
            }
            menu_line(ui, &pal);
            if menu_row(ui, Icon::Minus, t("Take out of this collection"), &pal, false) {
                self.actions.push(Action::TakeOut(paths));
            }
            return;
        }
        if one {
            // (A program has no row here: nothing to look at; the line comes only under rows.)
            let top = ui.cursor().min.y;
            if e.is_dir {
                if menu_row(ui, Icon::Folder, t("Open"), &pal, false) {
                    self.actions.push(Action::Open(e.clone()));
                }
            } else {
                if self.may_look(e) && menu_row(ui, Icon::Eye, t("Look at it"), &pal, false) {
                    self.actions.push(Action::Preview(e.clone()));
                }
                if self.may_tab(e) && menu_row(ui, Icon::Open, t("Open in a new tab"), &pal, false) {
                    self.actions.push(Action::OpenOutside(e.path.clone()));
                }
                self.edit_menu_row(ui, e);
                if matches!(e.kind, Kind::Text | Kind::Code) && self.may().pad && menu_row(ui, Icon::Pencil, t("Open a copy in Scratchpad"), &pal, false) {
                    self.pad_from_file(&e.path);
                }
            }
            if !matches!(self.place, Place::Files(_)) {
                if let Some(parent) = e.path.parent() {
                    if menu_row(ui, Icon::Folder, t("Go to its folder"), &pal, false) {
                        self.actions.push(Action::Go(Place::Files(parent.to_path_buf())));
                    }
                }
            }
            if ui.cursor().min.y > top {
                menu_line(ui, &pal);
            }
        }
        let all_starred = paths.iter().all(|p| self.starred(p));
        if menu_row(ui, if all_starred { Icon::StarFull } else { Icon::Star }, if all_starred { t("Remove the star") } else { t("Star") }, &pal, false) {
            self.actions.push(Action::Star(paths.clone()));
        }
        if menu_row(ui, Icon::Stack, t("Add to collection…"), &pal, false) {
            self.actions.push(Action::AskCollect(paths.clone()));
        }
        let own = self.root_kind() == Some(RootKind::Home);
        let may = self.may();
        if one && self.may_quick_share(e) && menu_row(ui, Icon::Copy, t("Copy a sharing link"), &pal, false) {
            self.actions.push(Action::QuickShare(e.path.clone()));
        }
        if one && !self.in_shared() && may.links && may.download && menu_row(ui, Icon::Link, t("Sharing link…"), &pal, false) {
            self.actions.push(Action::AskShare(e.path.clone()));
        }
        if one && own && e.is_dir && may.share && menu_row(ui, Icon::People, t("Share with people…"), &pal, false) {
            self.actions.push(Action::AskShareWith(e.path.clone()));
        }
        if may.download && menu_row(ui, Icon::Download, t("Download"), &pal, false) {
            self.actions.push(Action::SaveCopy(paths.clone()));
        }
        if may.download && menu_row(ui, Icon::Lock, t("Download encrypted…"), &pal, false) {
            self.actions.push(Action::SaveEncrypted(paths.clone()));
        }
        // Two text files: side by side, with what differs marked.
        if paths.len() == 2 {
            let two: Vec<Entry> = paths.iter().filter_map(|p| self.items.iter().find(|e| &e.path == p).cloned()).filter(|e| !e.is_dir && matches!(e.kind, Kind::Text | Kind::Code)).collect();
            if two.len() == 2 && menu_row(ui, Icon::Columns, t("Compare the two"), &pal, false) {
                self.compare_open(&two[0], &two[1]);
            }
        }
        menu_line(ui, &pal);
        // The name as text, for a message or a search elsewhere (several: one on each line).
        if menu_row(ui, Icon::Copy, if paths.len() == 1 { t("Copy the name") } else { t("Copy the names") }, &pal, false) {
            let names: Vec<String> = paths.iter().filter_map(|p| p.file_name()).map(|n| n.to_string_lossy().to_string()).collect();
            self.toast(if names.len() == 1 { tf("Copied: {name}", &[("name", &names[0])]) } else { tf("Copied {n} names", &[("n", &names.len())]) });
            ui.ctx().copy_text(names.join("\n"));
        }
        // Its address in Fileflop, for someone who may see it too (plan 052): no sharing link.
        if one && self.address_of(e).is_some() && menu_row(ui, Icon::Copy, t("Copy address"), &pal, false) {
            self.copy_address(e);
        }
        if one && menu_row(ui, Icon::Pencil, t("Rename…"), &pal, false) {
            self.actions.push(Action::AskRename(e.path.clone()));
        }
        if menu_row(ui, Icon::Copy, t("Make a copy"), &pal, false) {
            self.actions.push(Action::Duplicate(paths.clone()));
        }
        if matches!(self.place, Place::Files(_)) && self.may().upload && menu_row(ui, Icon::FolderPlus, if one { t("New folder with this…") } else { t("New folder with these…") }, &pal, false) {
            self.dialog = Some(Dialog::NewFolderWith { name: t("New folder").into(), paths: paths.clone() });
        }
        if menu_row(ui, Icon::Move, t("Move to…"), &pal, false) {
            self.actions.push(Action::AskTarget(paths.clone(), false));
        }
        if menu_row(ui, Icon::Copy, t("Copy to…"), &pal, false) {
            self.actions.push(Action::AskTarget(paths.clone(), true));
        }
        // Into another of the person's places: a shared section, a mount, their own files.
        for (i, root) in self.roots.clone().iter().enumerate() {
            if i != self.root && root.writable && menu_row(ui, Icon::Copy, &tf("Copy to \"{place}\"", &[("place", &root.name)]), &pal, false) {
                self.actions.push(Action::SendTo(paths.clone(), i));
            }
        }
        if menu_row(ui, Icon::Zip, t("Zip…"), &pal, false) {
            self.actions.push(Action::AskZip(paths.clone()));
        }
        if one && fileflop_shared::archive::listed(&e.name) && menu_row(ui, Icon::Folder, if model::ext_of(&e.name) == "zip" { t("Unzip here") } else { t("Unpack here") }, &pal, false) {
            self.actions.push(Action::Unzip(e.path.clone()));
        }
        menu_line(ui, &pal);
        if menu_row(ui, Icon::Trash, t("Move to the trash"), &pal, true) {
            self.actions.push(Action::AskDelete(paths));
        }
    }

    fn list(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let width = ui.available_width() - 8.0;
        let in_folder = matches!(self.place, Place::Files(_));
        // The columns the person chose, at their widths; a narrow window leaves some out so the names keep
        // their room (`listcols::lay_out`).
        let w_tick = crate::listcols::TICK;
        let field_cols = self.field_columns();
        let field_names: Vec<(String, String)> = field_cols.iter().map(|(id, f)| (id.clone(), f.name.clone())).collect();
        let laid = crate::listcols::lay_out(width, &self.settings, &field_names, in_folder);
        ui.ctx().data_mut(|d| d.insert_temp(egui::Id::unique(LEFT_OUT), laid.left_out.join(", ")));
        let badges = !laid.cols.iter().any(|c| c.what == crate::listcols::What::Kind);
        let w_name = laid.name;
        let selected_count = self.selected().len();
        let ticking = selected_count > 0;

        // The column names; a click sorts. At the left, a box for all.
        let (head, _) = ui.allocate_exact_size(egui::vec2(width, 28.0), Sense::hover());
        let all = Rect::from_min_size(Pos2::new(head.min.x, head.min.y), egui::vec2(w_tick, head.height()));
        let all_resp = ui.interact(all, ui.scope_id().with("tick-all"), Sense::click());
        let state = if selected_count == 0 { Tick::None } else if selected_count == self.items.len() { Tick::All } else { Tick::Some };
        let b = Rect::from_center_size(Pos2::new(all.center().x + 2.0, all.center().y), egui::vec2(16.0, 16.0));
        tick_box(ui.painter(), b, state, &pal);
        if all_resp.hovered() {
            ui.painter().rect_stroke(b.expand(2.0), CornerRadius::same(5), Stroke::new(1.0, pal.accent.gamma_multiply(0.5)), StrokeKind::Outside);
        }
        if all_resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(if state == Tick::All { t("Select nothing") } else { t("Select everything") }).clicked() {
            self.toggle_all();
        }
        let mut x = head.min.x + w_tick;
        let heads: Vec<(String, String, f32, Option<SortKey>)> = std::iter::once(("name".to_string(), t("Name").to_string(), w_name, Some(SortKey::Name))).chain(laid.cols.iter().map(|c| (c.id.clone(), c.label.clone(), c.w, c.what.sort()))).collect();
        for (id, label, w, key) in heads {
            let r = Rect::from_min_size(Pos2::new(x, head.min.y), egui::vec2(w, head.height()));
            x += w;
            let tx = if key == Some(SortKey::Name) { r.min.x + 4.0 } else { r.min.x };
            let Some(key) = key else {
                crate::listcols::head_label(ui.painter(), tx, r.center().y, &label, w, pal.faint);
                continue;
            };
            let resp = ui.interact(r, ui.scope_id().with(("col", &id)), Sense::click());
            let on = self.settings.sort_key == key && !matches!(self.place, Place::Photos | Place::Recent);
            let ink = if on { pal.accent } else if resp.hovered() { pal.text } else { pal.faint };
            let tw = crate::listcols::head_label(ui.painter(), tx, r.center().y, &label, w, ink);
            if on {
                let a = Rect::from_min_size(Pos2::new(tx + tw + 5.0, r.center().y - 5.0), egui::vec2(10.0, 10.0));
                // An arrow pointing up for "small first", down for "big first".
                let (top, bottom) = (a.min.y + 1.0, a.max.y - 1.0);
                let (tip, base) = if self.settings.sort_ascending { (top, bottom) } else { (bottom, top) };
                ui.painter().add(egui::Shape::line(vec![Pos2::new(a.min.x, base), Pos2::new(a.center().x, tip), Pos2::new(a.max.x, base)], Stroke::new(1.5, ink)));
            }
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                if self.settings.sort_key == key {
                    self.settings.sort_ascending = !self.settings.sort_ascending;
                } else {
                    self.settings.sort_key = key;
                    self.settings.sort_ascending = true;
                }
                self.save_settings();
                self.refresh_items();
            }
        }
        // (After the heads: a pull wins over a click that sorts.)
        self.list_head_pulls(ui, head, &laid);
        ui.painter().hline(head.x_range(), head.max.y, Stroke::new(1.0, pal.border));

        ui.spacing_mut().item_spacing.y = 2.0;
        let mut sa = ScrollArea::vertical().id_salt("list").auto_shrink([false, false]);
        if self.scroll_top {
            sa = sa.vertical_scroll_offset(0.0);
            self.scroll_top = false;
        }
        let now = model::now();
        let out = sa.show_rows(ui, ROW_HEIGHT, self.items.len(), |ui, range| {
            for i in range {
                let e = self.items[i].clone();
                let (rect, _) = ui.allocate_exact_size(egui::vec2(width, ROW_HEIGHT), Sense::hover());
                // (An id of its own, as a tile has.)
                let resp = ui.interact(rect, ui.scope_id().with(("item", &e.path)), Sense::click_and_drag());
                // The tick box sits on top of the row, so its click is its own.
                let tick_rect = Rect::from_min_size(rect.min, egui::vec2(w_tick, rect.height()));
                let tick = ui.interact(tick_rect, ui.scope_id().with(("tick", &e.path)), Sense::click());
                // Look, edit, download, share link, star: small buttons at the end of the name (`row_acts.rs`).
                // On the row under the pointer (or the one row selected, for a screen without a pointer) a card
                // of their own; on the others faint, and only where the name keeps its room. Their clicks are their own.
                let acts = self.row_acts(&e);
                // (Each button 34 wide, 4 around them.)
                let acts_w = acts.len() as f32 * 34.0 + 8.0;
                let only_selected = self.selection.len() == 1 && self.selection.contains(&e.path);
                let lit = ui.rect_contains_pointer(rect) || only_selected;
                let rel = self.rel(&e.path);
                let starred = self.meta.stars.contains(&rel) || self.elsewhere(&e.path).is_some();
                let shared = self.meta.link_for(&rel).is_some();
                let badge = if badges { model::kind_badge(&e.name, e.is_dir) } else { None };
                let lately = !e.is_dir && model::changed_lately(e.modified, now);
                let said = self.comment_count(&e.path);
                let others = if e.is_dir { Vec::new() } else { self.others_here(&e.path) };
                let star_act = acts.iter().any(|(_, _, a)| *a == RowAct::Star);
                // The marks beside the name (the star's only when there is no star button to say it).
                let marks_of = |p: &egui::Painter, star_mark: bool| {
                    (if star_mark { 20.0 } else { 0.0 })
                        + if others.is_empty() { 0.0 } else { 20.0 }
                        + if shared { 20.0 } else { 0.0 }
                        + if said > 0 { crate::comments::mark_width(p, said) + 6.0 } else { 0.0 }
                        + badge.as_ref().map(|b| kind_badge_width(p, b) + 8.0).unwrap_or(0.0)
                        + if lately { LATELY_WIDTH + 8.0 } else { 0.0 }
                };
                let icon_right = rect.min.x + w_tick + 4.0 + 30.0;
                let name_room = rect.min.x + w_tick + w_name - (icon_right + 12.0) - 12.0;
                let resting_fits = text_width(ui.painter(), &e.name, font(14.0)) + marks_of(ui.painter(), !star_act) + acts_w + 6.0 <= name_room;
                // (At rest only in a wide list: a small window stays calm, its buttons come with the pointer.)
                let show_acts = !acts.is_empty() && w_name > 300.0 && (lit || (resting_fits && w_name > 400.0));
                let star_mark = starred && !(show_acts && star_act);
                let act_resps: Vec<egui::Response> = if show_acts {
                    let left = rect.min.x + w_tick + w_name - 10.0 - acts_w + 4.0;
                    (0..acts.len())
                        .map(|k| {
                            let r = Rect::from_min_size(Pos2::new(left + k as f32 * 34.0 + 1.0, rect.center().y - 16.0), egui::vec2(32.0, 32.0));
                            ui.interact(r, ui.scope_id().with(("act", k, &e.path)), Sense::click())
                        })
                        .collect()
                } else {
                    Vec::new()
                };
                if ui.is_rect_visible(rect) {
                    let selected = self.selection.contains(&e.path);
                    let over = resp.hovered() || tick.hovered() || act_resps.iter().any(|r| r.hovered());
                    let p = ui.painter().clone();
                    if selected {
                        p.rect(rect, CornerRadius::same(9), pal.accent_soft, Stroke::new(1.0, pal.accent.gamma_multiply(0.6)), StrokeKind::Inside);
                    } else if over {
                        p.rect_filled(rect, CornerRadius::same(9), pal.hover);
                    }
                    if over || selected || ticking {
                        let b = Rect::from_center_size(Pos2::new(tick_rect.center().x + 2.0, rect.center().y), egui::vec2(16.0, 16.0));
                        tick_box(&p, b, if selected { Tick::All } else { Tick::None }, &pal);
                    }
                    let icon = Rect::from_min_size(Pos2::new(rect.min.x + w_tick + 4.0, rect.center().y - 15.0), egui::vec2(30.0, 30.0));
                    match self.thumbs.get(&e) {
                        Some(tex) => paint_texture(ui, &tex, icon, true, 6),
                        None if e.is_dir => theme::folder_art(&p, icon.shrink(1.0), &pal),
                        None => match self.thumbs.head(&e) {
                            Some(lines) => text_head(&p, icon, &lines, &pal),
                            None => theme::file_art(&p, icon, e.kind, "", &pal),
                        },
                    }
                    let marks = marks_of(&p, star_mark) + if show_acts { acts_w + 6.0 } else { 0.0 };
                    let name_x = icon.max.x + 12.0;
                    let name_w = (rect.min.x + w_tick + w_name - name_x - 12.0 - marks).max(24.0);
                    let name = elided(&p, &e.name, font(14.0), pal.text, name_w);
                    let name_right = name_x + name.size().x;
                    let where_line = if let Some(i) = self.collection_item(&e.path) { Some(i.place.clone()).filter(|w| !w.is_empty()) } else if let Some(l) = self.found_line(&e.path) { Some(l) } else if in_folder { None } else { Some(self.where_words(&e.path)) };
                    let name_y = match where_line {
                        Some(w) => {
                            let y = rect.min.y + 5.0;
                            let h = name.size().y;
                            p.galley(Pos2::new(name_x, y), name, pal.text);
                            let g = elided(&p, &w, font(11.5), pal.faint, name_w + marks);
                            p.galley(Pos2::new(name_x, rect.min.y + 24.0), g, pal.faint);
                            y + h / 2.0
                        }
                        None => {
                            p.galley(Pos2::new(name_x, rect.center().y - name.size().y / 2.0), name, pal.text);
                            rect.center().y
                        }
                    };
                    let mut mx = name_right + 8.0;
                    if lately {
                        lately_mark(&p, mx, name_y, &pal);
                        mx += LATELY_WIDTH + 8.0;
                    }
                    if let Some(b) = &badge {
                        mx += kind_badge(&p, mx, name_y, b, selected, &pal) + 8.0;
                    }
                    if !others.is_empty() {
                        crate::opens::mark(ui, &p, Rect::from_min_size(Pos2::new(mx, name_y - 7.0), egui::vec2(14.0, 14.0)), &others, &e.path, &pal);
                        mx += 20.0;
                    }
                    if star_mark {
                        icons::draw(&p, Rect::from_min_size(Pos2::new(mx, name_y - 7.0), egui::vec2(14.0, 14.0)), Icon::StarFull, pal.star);
                        mx += 20.0;
                    }
                    if shared {
                        icons::draw(&p, Rect::from_min_size(Pos2::new(mx, name_y - 7.0), egui::vec2(14.0, 14.0)), Icon::Link, pal.accent);
                        mx += 20.0;
                    }
                    if said > 0 {
                        crate::comments::count_mark(&p, mx, name_y, said, &pal, false);
                    }
                    let lit = lit || act_resps.iter().any(|r| r.hovered());
                    if let (Some(first), Some(last), true) = (act_resps.first(), act_resps.last(), lit) {
                        // The bar: a card of its own floating on the row, with a soft shadow under it.
                        let bar = Rect::from_min_max(first.rect.min - egui::vec2(4.0, 2.0), last.rect.max + egui::vec2(4.0, 2.0));
                        let shade = Color32::from_black_alpha(if pal.dark { 70 } else { 26 });
                        p.add(egui::epaint::RectShape::filled(bar.translate(egui::vec2(0.0, 2.0)).expand(1.0), CornerRadius::same(13), shade).with_blur_width(8.0));
                        p.rect(bar, CornerRadius::same(12), pal.card, Stroke::new(1.0, pal.border), StrokeKind::Inside);
                    }
                    for (r, (icon, _, act)) in act_resps.iter().zip(&acts) {
                        // Each has its own colour under the pointer; a star that is on keeps its colour.
                        let tint = crate::row_acts::act_tint(*act, &pal);
                        let on = *act == RowAct::Star && starred;
                        let (size, ink) = if r.is_pointer_button_down_on() {
                            (18.0, tint)
                        } else if r.hovered() {
                            p.rect_filled(r.rect.shrink(1.0), CornerRadius::same(9), tint.gamma_multiply(if pal.dark { 0.22 } else { 0.16 }));
                            (21.0, tint)
                        } else if on {
                            (if lit { 19.0 } else { 17.0 }, if lit { pal.star } else { pal.star.gamma_multiply(0.8) })
                        } else if lit {
                            (19.0, pal.text)
                        } else {
                            (17.0, pal.faint.gamma_multiply(0.75))
                        };
                        icons::draw(&p, Rect::from_center_size(r.rect.center(), egui::vec2(size, size)), *icon, ink);
                    }
                    self.list_cells(&p, rect.min.x + w_tick + w_name, rect.center().y, &e, &rel, &laid, &field_cols);
                }
                self.tick_clicks(&tick, &e);
                self.item_clicks(ui, &resp, &e);
                for (r, (_, tip, act)) in act_resps.into_iter().zip(acts) {
                    if r.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tip).clicked() {
                        self.row_act(&e, act);
                    }
                }
            }
            ui.add_space(6.0);
        });
        self.page_scrolls(&out);
    }

    // ───────────────────────── the details panel ─────────────────────────

    fn details(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let Some(e) = self.single().cloned() else {
            return self.details_overview(ui);
        };
        if self.shown_collection().is_some() {
            return self.collection_details(ui, &e);
        }
        if let Some(item) = self.elsewhere(&e.path).cloned() {
            return self.starred_details(ui, &e, &item);
        }
        if self.details_tabs(ui, &e.path) {
            return self.comments_panel(ui, &e.path);
        }
        let rel = self.rel(&e.path);
        ScrollArea::vertical().id_salt("details").auto_shrink([false, false]).show(ui, |ui| {
            let w = ui.available_width();
            // The picture.
            let (well, resp) = ui.allocate_exact_size(egui::vec2(w, 176.0), Sense::click());
            let fill = if pal.dark { Color32::from_rgb(17, 19, 26) } else { Color32::from_rgb(241, 243, 249) };
            ui.painter().rect_filled(well, CornerRadius::same(10), fill);
            match self.thumbs.get(&e) {
                Some(tex) => paint_texture(ui, &tex, well.shrink(6.0), false, 6),
                None => {
                    let art = Rect::from_center_size(well.center(), egui::vec2(92.0, 92.0));
                    if e.is_dir {
                        theme::folder_art(ui.painter(), art, &pal);
                    } else {
                        theme::file_art(ui.painter(), art, e.kind, &model::ext_of(&e.name), &pal);
                    }
                }
            }
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                self.actions.push(Action::Open(e.clone()));
            }
            ui.add_space(8.0);
            ui.add(egui::Label::new(RichText::new(&e.name).font(font(16.0)).color(pal.text)).wrap().selectable(true));
            ui.label(RichText::new(e.kind.label(&e.name)).font(font(12.5)).color(pal.subtle));
            ui.add_space(8.0);

            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let starred = self.meta.stars.contains(&rel);
                if soft_button(ui, if starred { t("Starred") } else { t("Star") }, Some(if starred { Icon::StarFull } else { Icon::Star }), &pal, false).clicked() {
                    self.actions.push(Action::Star(vec![e.path.clone()]));
                }
                if !self.in_shared() && self.may().links && self.may().download && soft_button(ui, if self.meta.link_for(&rel).is_some() { t("Link made") } else { t("Link") }, Some(Icon::Link), &pal, false).on_hover_text(t("Sharing link…")).clicked() {
                    self.actions.push(Action::AskShare(e.path.clone()));
                }
                if self.may_tab(&e) && icon_button(ui, Icon::Open, t("Open in a new tab"), &pal, false, true).clicked() {
                    self.actions.push(Action::OpenOutside(e.path.clone()));
                }
            });
            self.edit_button(ui, &e);
            // Its address in Fileflop (plan 052), apart from the sharing link above.
            if self.address_of(&e).is_some() {
                ui.add_space(6.0);
                if soft_button(ui, t("Copy address"), Some(Icon::Copy), &pal, false).clicked() {
                    self.copy_address(&e);
                }
            }
            // A folder of the person's own files can be shared with people here.
            if e.is_dir && self.root_kind() == Some(RootKind::Home) {
                ui.add_space(6.0);
                if self.may().share && soft_button(ui, t("Share with people…"), Some(Icon::People), &pal, false).clicked() {
                    self.actions.push(Action::AskShareWith(e.path.clone()));
                }
                let with: Vec<String> = self.shares_of(&rel).iter().map(|s| s.receiver()).collect();
                if !with.is_empty() {
                    ui.add(egui::Label::new(RichText::new(tf("Shared with {names}", &[("names", &with.join(", "))])).font(font(12.5)).color(pal.subtle)).wrap().selectable(true));
                }
            }
            ui.add_space(10.0);

            // The rating.
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                let (cell, _) = ui.allocate_exact_size(egui::vec2(80.0, 18.0), Sense::hover());
                ui.painter().text(cell.left_center(), Align2::LEFT_CENTER, t("Rating"), font(12.5), pal.faint);
                if let Some(n) = rating_marks(ui, self.meta.rating(&rel), &pal, self.writable()) {
                    self.rate(&e.path, n);
                }
            });
            ui.add_space(4.0);

            // Facts.
            if e.is_dir {
                self.size_line(ui, &e.path, 80.0);
            }
            let detail = self.detail_for(&e);
            let detail = (detail.size, detail.model, detail.photo.clone());
            let mut facts: Vec<(String, String)> = Vec::new();
            if !e.is_dir {
                facts.push((t("Size").into(), model::human_size(e.size)));
            }
            if let Some((pw, ph)) = detail.0 {
                facts.push((t("Picture").into(), format!("{pw} × {ph}")));
            }
            if let Some((tris, b)) = detail.1 {
                facts.push((t("Model").into(), tn(tris, "1 triangle", "{n} triangles")));
                facts.push((t("Measures").into(), format!("{:.1} × {:.1} × {:.1}", b[0], b[1], b[2])));
            }
            facts.extend(self.who_and_when(&e));
            facts.extend(self.open_line(&e));
            let folder = e.path.parent().map(|d| model::rel(&self.home, d)).unwrap_or_default();
            facts.push((t("Where").into(), if folder.is_empty() { self.root_name() } else { format!("{} / {}", self.root_name(), folder.replace('/', " / ")) }));
            facts.extend(detail.2);
            for (label, value) in facts {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    let (cell, _) = ui.allocate_exact_size(egui::vec2(80.0, 18.0), Sense::hover());
                    ui.painter().text(cell.left_center(), Align2::LEFT_CENTER, label, font(12.5), pal.faint);
                    ui.add(egui::Label::new(RichText::new(value).font(font(12.5)).color(pal.text)).wrap().selectable(true));
                });
            }
            ui.add_space(12.0);

            self.collections_detail(ui, &e);
            ui.add_space(12.0);

            // Fields of one's own (fields.rs).
            self.fields_detail(ui, &e);

            // Tags.
            caption(ui, t("Tags"), &pal);
            ui.add_space(2.0);
            let tags = self.meta.tags.get(&rel).cloned().unwrap_or_default();
            let mut remove = None;
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(5.0, 5.0);
                for t in &tags {
                    if chip(ui, t, &pal, true) {
                        remove = Some(t.clone());
                    }
                }
                let edit = egui::TextEdit::singleline(&mut self.tag_input).hint_text(RichText::new(t("Add a tag")).color(pal.faint)).desired_width(92.0).font(font(12.5)).margin(Margin::symmetric(8, 4));
                let r = ui.add(edit);
                if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    let t = self.tag_input.trim().trim_matches(',').to_lowercase();
                    if !t.is_empty() && !tags.contains(&t) {
                        self.meta.tags.entry(rel.clone()).or_default().push(t);
                        self.save_meta();
                    }
                    self.tag_input.clear();
                    r.request_focus();
                }
            });
            if let Some(t) = remove {
                if let Some(list) = self.meta.tags.get_mut(&rel) {
                    list.retain(|x| *x != t);
                    if list.is_empty() {
                        self.meta.tags.remove(&rel);
                    }
                }
                self.save_meta();
            }
            ui.add_space(12.0);

            // A note.
            caption(ui, t("Note"), &pal);
            ui.add_space(2.0);
            let mut note = self.meta.notes.get(&rel).cloned().unwrap_or_default();
            let r = ui.add(egui::TextEdit::multiline(&mut note).hint_text(RichText::new(t("Write something to remember about this…")).color(pal.faint)).desired_width(w).desired_rows(3).font(font(13.0)).margin(Margin::symmetric(8, 6)));
            if r.changed() {
                if note.trim().is_empty() {
                    self.meta.notes.remove(&rel);
                } else {
                    self.meta.notes.insert(rel.clone(), note);
                }
            }
            if r.lost_focus() {
                self.save_meta();
            }
        });
    }

    /// "Size" of a folder: worked out on the server only when asked, as that can take a while.
    pub(crate) fn size_line(&mut self, ui: &mut Ui, dir: &Path, label_width: f32) {
        let pal = self.pal;
        // Another folder is shown now: the answer about the last one is forgotten.
        if self.folder_size.as_ref().map(|a| a.path != dir).unwrap_or(false) {
            self.folder_size = None;
        }
        let answer = self.size_of(dir).map(|a| a.answer.clone());
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            let (cell, _) = ui.allocate_exact_size(egui::vec2(label_width, 18.0), Sense::hover());
            ui.painter().text(cell.left_center(), Align2::LEFT_CENTER, t("Size"), font(12.5), pal.faint);
            let files = |n: u64| tn(n, "1 file", "{n} files");
            let words = match answer {
                None => {
                    let r = ui.add(egui::Label::new(RichText::new(t("Work it out")).font(font(12.5)).color(pal.accent).underline()).sense(Sense::click()));
                    if r.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(t("Count every file inside, folders inside too. Links are not followed.")).clicked() {
                        self.ask_size(dir.to_path_buf());
                    }
                    return;
                }
                Some(None) => t("Working it out…").to_string(),
                Some(Some(Ok(s))) if s.complete => format!("{} · {}", files(s.files), model::human_size(s.bytes)),
                Some(Some(Ok(s))) if s.files > 0 => tf("Not known: it took too long. So far {files} · {size}", &[("files", &files(s.files)), ("size", &model::human_size(s.bytes))]),
                Some(Some(Ok(_))) => t("Not known: it took too long.").to_string(),
                Some(Some(Err(_))) => t("Not known: the server didn't say.").to_string(),
            };
            ui.add(egui::Label::new(RichText::new(words).font(font(12.5)).color(pal.text)).wrap().selectable(true));
        });
    }

    /// The details panel when nothing (or more than one thing) is selected.
    fn details_overview(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let selected = self.selected();
        // With nothing selected in a folder, the folder itself has comments too.
        if let (true, Place::Files(d)) = (selected.is_empty(), self.place.clone()) {
            if self.details_tabs(ui, &d) {
                return self.comments_panel(ui, &d);
            }
        }
        let w = ui.available_width();
        let (well, _) = ui.allocate_exact_size(egui::vec2(w, 132.0), Sense::hover());
        gradient_rect(ui.painter(), well, 10.0, if pal.dark { 0.55 } else { 0.95 });
        let p = ui.painter();
        if selected.len() > 1 {
            let size = self.selected_size();
            p.text(well.center() - egui::vec2(0.0, 10.0), Align2::CENTER_CENTER, format!("{}", selected.len()), font(40.0), Color32::WHITE);
            p.text(well.center() + egui::vec2(0.0, 26.0), Align2::CENTER_CENTER, tf("items selected · {size}", &[("size", &model::human_size(size))]), font(13.0), Color32::from_white_alpha(230));
            ui.add_space(12.0);
            ui.label(RichText::new(t("Use the buttons above the files, or right-click the selection, to star, move, zip or delete them together.")).font(font(13.0)).color(pal.subtle));
            return;
        }
        let (title, line) = match &self.place {
            Place::Files(d) if *d == self.home => (
                self.root_name(),
                match self.roots.get(self.root) {
                    Some(r) if r.kind == RootKind::Section => t("A shared section: everyone sees it").to_string(),
                    Some(r) if r.kind == RootKind::Mount => t("A mounted folder").to_string(),
                    Some(r) if r.kind == RootKind::Shared && r.writable => tf("{name}'s folder, shared with you: you can view and edit", &[("name", &r.owner)]),
                    Some(r) if r.kind == RootKind::Shared => tf("{name}'s folder, shared with you: you can view", &[("name", &r.owner)]),
                    _ => t("Your own files").to_string(),
                },
            ),
            Place::Files(d) => (d.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(), t("Folder").to_string()),
            Place::Photos => (t("Photos").into(), t("Every picture, newest first").into()),
            Place::Recent => (t("Recent").into(), t("What changed last").into()),
            Place::Starred => (t("Starred").into(), t("Kept close at hand").into()),
            Place::Search => (t("Search").into(), if self.inside.on { t("By name, by tag and inside files").into() } else { t("By name and by tag").into() }),
            Place::Collection(_) => (self.collection_name(), self.collection_line()),
            _ => (String::new(), String::new()),
        };
        let icon = if self.shown_collection().is_some() { Icon::Stack } else { Icon::Folder };
        icons::draw(p, Rect::from_center_size(well.center() - egui::vec2(0.0, 14.0), egui::vec2(38.0, 38.0)), icon, Color32::WHITE);
        let g = elided(p, &title, font(15.5), Color32::WHITE, w - 30.0);
        p.galley(Pos2::new(well.center().x - g.size().x / 2.0, well.center().y + 18.0), g, Color32::WHITE);
        ui.add_space(12.0);
        ui.label(RichText::new(line).font(font(13.0)).color(pal.subtle));
        ui.add_space(6.0);
        let (files, size) = self.file_totals();
        for (label, value) in [(t("Shown here"), crate::app::count_words(self.items.len())), (t("Files"), format!("{} · {}", files, model::human_size(size)))] {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                let (cell, _) = ui.allocate_exact_size(egui::vec2(90.0, 18.0), Sense::hover());
                ui.painter().text(cell.left_center(), Align2::LEFT_CENTER, label, font(12.5), pal.faint);
                ui.label(RichText::new(value).font(font(12.5)).color(pal.text));
            });
        }
        if let Place::Files(d) = self.place.clone() {
            self.size_line(ui, &d, 90.0);
        }
        ui.add_space(14.0);
        caption(ui, t("Good to know"), &pal);
        ui.add_space(2.0);
        let drop_tip = if self.lent_shown() {
            t("Shared with you to look at: nothing here can be changed.")
        } else if self.shown_collection().is_some() {
            t("Drag things onto another collection in the sidebar to add them there too.")
        } else if self.writable() { t("Drag things onto a folder to move them; drop files from your computer to add them.") } else { t("You can look here, but not change anything.") };
        for tip in [t("Click something to see its details here."), t("Double-click to open it; Space to look at it."), drop_tip, t("Right-click for everything else.")] {
            ui.horizontal_top(|ui| {
                let (dot, _) = ui.allocate_exact_size(egui::vec2(10.0, 18.0), Sense::hover());
                ui.painter().circle_filled(dot.center(), 2.5, pal.accent);
                ui.add(egui::Label::new(RichText::new(tip).font(font(12.5)).color(pal.subtle)).wrap());
            });
        }
    }
}
