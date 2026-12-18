//! Videos, sound and PDFs inside Fileflop's own viewer (plan 055). The page is egui drawn on a canvas; the
//! browser plays and shows these itself, in an HTML `<video>`, `<audio>` or `<iframe>` laid over the canvas
//! exactly where the viewer's content is (`static/start.js`, "fileflopMedia…"). Each frame the viewer claims the
//! place (`Overlay::claim`); at the end of the frame (`FileflopApp::media_frame`) the element is put there, hidden
//! while a dialog, a menu or files dragged in are over the page, made smaller for the toasts and cards at the
//! foot, and removed when nothing claims it (the viewer closed, another file, signed out).
//!
//! Addresses are the server's checked routes, with the session cookie: `/api/file?…&mode=inline` (a PDF is
//! framed only by this page: `api::send_inline_from` on the server), `/api/playable/file` for a copy the server
//! made playable (playable.rs there). Subtitles beside a video (`film.vtt`, `film.srt`, `film.en.srt`) are read
//! as text and handed over as cues, so no other address is needed. Where the overlay can't work (the picture
//! program, a browser without the script's part, a browser that shows no PDFs) the file opens in a tab of its
//! own, as before.

use crate::app::{FileflopApp, ViewContent};
use crate::icons::Icon;
use crate::lang::t;
use crate::model::{self, Entry, Kind};
use crate::net;
use crate::theme::{self, font};
use crate::widgets::*;
use eframe::egui::{self, Align2, CornerRadius, Rect};
use fileflop_shared::playable::{Making, Playable};

/// What the overlay shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shows {
    Video,
    Sound,
    Pdf,
}

impl Shows {
    fn word(self) -> &'static str {
        match self {
            Shows::Video => "video",
            Shows::Sound => "audio",
            Shows::Pdf => "pdf",
        }
    }
}

/// One video, sound file or PDF in the viewer.
pub struct Player {
    pub shows: Shows,
    /// The address played or shown: one of the server's checked routes.
    pub src: String,
    pub poster: Option<String>,
    /// The original's place and path (for its playable copy and subtitles); None for a PDF made elsewhere.
    pub of: Option<(String, String)>,
    /// Subtitles found beside a video, once read.
    pub tracks: Vec<Track>,
    /// Subtitle files still being read.
    pub tracks_waiting: usize,
    /// The browser said it can't play it: the card with Download and "Make a playable copy" is shown.
    pub cant_play: bool,
    /// How the playable copy stands, as last heard from the server.
    pub copy: Option<Playable>,
    /// When to ask again how the copy stands (while it is being made).
    pub ask_at: Option<web_time::Instant>,
    /// Playing the copy the server made (so no second copy is offered when that fails too).
    pub playing_copy: bool,
    /// Start playing at once (the next of the folder's sound files, "play the folder").
    pub autoplay: bool,
}

impl Player {
    fn new(shows: Shows, src: String) -> Player {
        Player { shows, src, poster: None, of: None, tracks: Vec::new(), tracks_waiting: 0, cant_play: false, copy: None, ask_at: None, playing_copy: false, autoplay: false }
    }

    /// Whether the overlay plays it now (space plays and pauses it).
    pub fn plays(&self) -> bool {
        self.shows != Shows::Pdf && !self.cant_play
    }
}

/// A PDF at this address shown in the viewer, by the browser's own PDF viewer in a frame of this page (a
/// button opens it in a tab of its own where that can't be). Only one of Fileflop's own routes (`/api/…`) is
/// shown, and the server must send it as `application/pdf` (it is framed by nothing else). For a PDF made of
/// another file (plan 054): `viewer.content = media::show_pdf(&url)`.
pub fn show_pdf(url: &str) -> ViewContent {
    if !own_address(url) {
        return ViewContent::Nothing(t("This file couldn't be shown.").into());
    }
    ViewContent::Media(Box::new(Player::new(Shows::Pdf, url.to_string())))
}

/// Whether a PDF can be shown inside the viewer here (the overlay is there and the browser shows PDFs in a page).
pub fn shows_pdfs() -> bool {
    browser::can(Shows::Pdf)
}

/// An address of this server's own routes: `/api/…`, nothing that names another site.
fn own_address(url: &str) -> bool {
    url.starts_with("/api/") && !url.contains("//") && !url.contains('\\') && !url.chars().any(|c| c.is_control() || c == ' ')
}

/// A subtitle track: its name in the player's menu, its language when the name says one, and its cues.
#[derive(Clone, Debug, PartialEq)]
pub struct Track {
    pub label: String,
    pub lang: String,
    pub cues: Vec<Cue>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Cue {
    pub start: f64,
    pub end: f64,
    pub text: String,
}

/// The most cues read from one subtitle file.
const CUES_MOST: usize = 20_000;

/// The cues of a subtitle file, SubRip (`.srt`) or WebVTT (`.vtt`): blocks with a line "start --> end" and the
/// text under it. Headers, notes, styles and blocks that can't be read are left out; so are SubRip's position
/// marks (`{\an8}`). The text stays as it is (the browser reads `<i>` and `<b>`, and leaves out other marks).
pub fn parse_subtitles(text: &str) -> Vec<Cue> {
    let text = text.trim_start_matches('\u{feff}').replace("\r\n", "\n").replace('\r', "\n");
    let mut out = Vec::new();
    for block in text.split("\n\n") {
        let lines: Vec<&str> = block.lines().collect();
        let Some(at) = lines.iter().position(|l| l.contains("-->")) else { continue };
        let (from, to) = lines[at].split_once("-->").unwrap_or_default();
        let to = to.split_whitespace().next().unwrap_or_default();
        let (Some(start), Some(end)) = (time_of(from.trim()), time_of(to)) else { continue };
        let words: Vec<String> = lines[at + 1..].iter().map(|l| strip_marks(l)).collect();
        let words = words.join("\n").trim().to_string();
        if end <= start || words.is_empty() {
            continue;
        }
        out.push(Cue { start, end, text: words });
        if out.len() >= CUES_MOST {
            break;
        }
    }
    out
}

/// "01:02:03,450", "01:02:03.450" or "02:03.450", in seconds.
fn time_of(s: &str) -> Option<f64> {
    let s = s.replace(',', ".");
    let parts: Vec<&str> = s.split(':').collect();
    let (h, m, sec) = match parts.as_slice() {
        [h, m, sec] => (h.parse::<f64>().ok()?, m.parse::<f64>().ok()?, sec.parse::<f64>().ok()?),
        [m, sec] => (0.0, m.parse::<f64>().ok()?, sec.parse::<f64>().ok()?),
        _ => return None,
    };
    let all = [h, m, sec];
    (all.iter().all(|x| x.is_finite() && *x >= 0.0) && m < 60.0 && sec < 60.0).then_some(h * 3600.0 + m * 60.0 + sec)
}

fn strip_marks(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(i) = rest.find("{\\") {
        out.push_str(&rest[..i]);
        match rest[i..].find('}') {
            Some(j) => rest = &rest[i + j + 1..],
            None => {
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}

/// The subtitle files beside a video of this name, among the names of its folder: "film.vtt", "film.srt",
/// "film.en.srt" (with its language). (name, language) in the order of the names.
pub fn subtitles_beside(video: &str, names: &[String]) -> Vec<(String, String)> {
    let stem = match video.rsplit_once('.') {
        Some((s, _)) if !s.is_empty() => s,
        _ => return Vec::new(),
    };
    let mut found: Vec<(String, String)> = names
        .iter()
        .filter_map(|n| {
            let (base, ending) = n.rsplit_once('.')?;
            if !matches!(ending.to_ascii_lowercase().as_str(), "vtt" | "srt") {
                return None;
            }
            if base == stem {
                return Some((n.clone(), String::new()));
            }
            let lang = base.strip_prefix(stem)?.strip_prefix('.')?;
            (lang.len() <= 12 && !lang.is_empty() && lang.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')).then(|| (n.clone(), lang.to_string()))
        })
        .collect();
    found.sort();
    found.truncate(8);
    found
}

/// Where the element goes, in the browser's measure (CSS pixels from the top left of the page).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CssBox {
    pub left: f32,
    pub top: f32,
    pub width: f32,
    pub height: f32,
}

/// The smallest element worth showing; smaller, it is hidden.
const LEAST: egui::Vec2 = egui::vec2(120.0, 40.0);

/// Where the element goes: the content's place (in egui's points), made smaller so that nothing in `covers`
/// (toasts, cards drawn over the page) is under it: of what is left beside each, the biggest part is kept.
/// None: too little is left, it is hidden. Points are CSS pixels times the page's zoom.
pub fn place(content: Rect, covers: &[Rect], zoom: f32) -> Option<CssBox> {
    let mut r = content;
    for c in covers {
        if !r.intersects(*c) {
            continue;
        }
        let parts = [
            Rect::from_min_max(r.min, egui::pos2(r.max.x, c.min.y)),
            Rect::from_min_max(egui::pos2(r.min.x, c.max.y), r.max),
            Rect::from_min_max(r.min, egui::pos2(c.min.x, r.max.y)),
            Rect::from_min_max(egui::pos2(c.max.x, r.min.y), r.max),
        ];
        r = parts.into_iter().filter(|p| p.width() > 0.0 && p.height() > 0.0).max_by(|a, b| a.area().total_cmp(&b.area()))?;
    }
    if r.width() < LEAST.x || r.height() < LEAST.y || !r.is_finite() {
        return None;
    }
    let z = zoom.max(0.1);
    let (left, top) = ((r.min.x * z).round(), (r.min.y * z).round());
    Some(CssBox { left, top, width: (r.max.x * z).round() - left, height: (r.max.y * z).round() - top })
}

/// What the viewer asked to be shown this frame.
struct Claim {
    shows: Shows,
    src: String,
    poster: Option<String>,
    title: String,
    autoplay: bool,
    rect: Rect,
    /// The subtitles, once all are read (JSON for the script).
    tracks: Option<String>,
}

/// The overlay as the page told the browser.
#[derive(Default)]
pub struct Overlay {
    claim: Option<Claim>,
    told: Option<String>,
    told_box: Option<Option<CssBox>>,
    told_tracks: Option<String>,
    /// The next player made starts playing at once ("play the folder").
    autoplay_next: bool,
    woken: bool,
}

/// The ids of what egui draws over the page at its foot: the toasts, "Undo", the uploads card (pages.rs, uploads.rs).
const COVERS: [(&str, egui::Order); 3] = [("toasts", egui::Order::Tooltip), ("undo", egui::Order::Foreground), ("uploads", egui::Order::Foreground)];

impl FileflopApp {
    /// What the viewer shows for a video, a sound file or a PDF of the person's, where `shown_here` says the
    /// overlay works: the browser's own player in the viewer (elsewhere, as before: a tab of its own).
    pub fn media_content(&mut self, e: &Entry) -> ViewContent {
        let shows = match e.kind {
            Kind::Video => Shows::Video,
            Kind::Audio => Shows::Sound,
            _ => Shows::Pdf,
        };
        let plays = fileflop_shared::endings::of(&e.name).shown_as.is_some();
        let mut p = Player::new(shows, self.file_url(&e.path, "inline"));
        p.autoplay = std::mem::take(&mut self.media.autoplay_next);
        let (root, path) = self.read_at(&e.path);
        p.of = Some((root.clone(), path.clone()));
        if shows == Shows::Video && self.thumbs.kinds.contains(&Kind::Video) {
            p.poster = Some(net::url("/api/preview", &[("root", &root), ("path", &path)]));
        }
        // (What browsers don't play, by the table of endings: straight to the card. The picture program's
        // FILEFLOP_SHOT_MEDIA=cant shows it for any.)
        p.cant_play = !plays || browser::shot_cant();
        if p.cant_play {
            self.ask_playable(&e.path);
        }
        if shows == Shows::Video {
            self.read_subtitles(e, &mut p);
        }
        ViewContent::Media(Box::new(p))
    }

    /// Reads the subtitle files beside a video (in the folder shown); they are handed to the player when all came.
    fn read_subtitles(&mut self, e: &Entry, p: &mut Player) {
        let dir = e.path.parent().map(|d| d.to_path_buf()).unwrap_or_default();
        let names: Vec<String> = self.items.iter().filter(|x| !x.is_dir && x.path.parent() == Some(dir.as_path())).map(|x| x.name.clone()).collect();
        let found = subtitles_beside(&e.name, &names);
        p.tracks_waiting = found.len();
        for (name, lang) in found {
            let (root, path) = self.read_at(&dir.join(&name));
            let at = e.path.clone();
            #[derive(serde::Deserialize)]
            struct Text {
                text: String,
            }
            self.get(net::url("/api/text", &[("root", &root), ("path", &path)]), move |app, r: Result<Text, String>| {
                let Some(p) = app.player_of(&at) else { return };
                p.tracks_waiting = p.tracks_waiting.saturating_sub(1);
                if let Ok(t) = r {
                    let cues = parse_subtitles(&t.text);
                    if !cues.is_empty() {
                        p.tracks.push(Track { label: name, lang, cues });
                        p.tracks.sort_by(|a, b| a.label.cmp(&b.label));
                    }
                }
            });
        }
    }

    /// The player of the file looked at, when it is this one.
    fn player_of(&mut self, path: &std::path::Path) -> Option<&mut Player> {
        let v = self.viewer.as_mut().filter(|v| v.entry.path == path)?;
        match &mut v.content {
            ViewContent::Media(p) => Some(p),
            _ => None,
        }
    }

    /// Asks the server how the playable copy of this file stands; a copy that is there is played at once.
    fn ask_playable(&mut self, at: &std::path::Path) {
        let Some((root, path)) = self.player_of(at).and_then(|p| p.of.clone()) else {
            // (Not in the viewer yet: asked for the file itself.)
            let (root, path) = self.read_at(at);
            return self.ask_playable_at(at.to_path_buf(), root, path);
        };
        self.ask_playable_at(at.to_path_buf(), root, path);
    }

    fn ask_playable_at(&mut self, at: std::path::PathBuf, root: String, path: String) {
        self.get(net::url("/api/playable", &[("root", &root), ("path", &path)]), move |app, r: Result<Playable, String>| app.playable_heard(&at, r));
    }

    fn playable_heard(&mut self, at: &std::path::Path, r: Result<Playable, String>) {
        let Some(p) = self.player_of(at) else { return };
        let state = match r {
            Ok(s) => s,
            // (Refused for now, as when another copy is being made: it may be asked again.)
            Err(e) => Playable { can: p.copy.as_ref().is_some_and(|c| c.can), state: Making::Failed, done: None, said: e },
        };
        p.ask_at = (state.state == Making::Making).then(|| web_time::Instant::now() + web_time::Duration::from_millis(1000));
        if state.state == Making::Ready && !p.playing_copy {
            if let Some((root, path)) = &p.of {
                p.src = net::url("/api/playable/file", &[("root", root), ("path", path)]);
                p.playing_copy = true;
                p.cant_play = false;
            }
        }
        p.copy = Some(state);
    }

    /// (The player is handed in: while the viewer is drawn it is taken out of the app, so it can't be looked up.)
    fn make_playable(&mut self, at: &std::path::Path, p: &mut Player) {
        let Some((root, path)) = p.of.clone() else { return };
        p.copy = Some(Playable { can: true, state: Making::Making, done: None, said: String::new() });
        let at = at.to_path_buf();
        self.post(&net::url("/api/playable", &[("root", &root), ("path", &path)]), &(), move |app, r: Result<Playable, String>| app.playable_heard(&at, r));
    }

    /// The viewer's content for a video, sound file or PDF: the place the overlay takes, and what egui draws
    /// around or instead of it.
    pub fn media_ui(&mut self, ui: &mut egui::Ui, e: &Entry, p: &mut Player, area: Rect) {
        let pal = self.pal;
        let stage = if pal.dark { egui::Color32::from_rgb(11, 13, 18) } else { egui::Color32::from_rgb(236, 239, 246) };
        ui.painter().rect_filled(area, CornerRadius::same(14), stage);
        if let Some(when) = p.ask_at {
            if web_time::Instant::now() >= when {
                p.ask_at = None;
                if let Some((root, path)) = p.of.clone() {
                    self.ask_playable_at(e.path.clone(), root, path);
                }
            } else {
                ui.ctx().request_repaint_after(when - web_time::Instant::now());
            }
        }
        if !browser::can(p.shows) && p.of.is_none() {
            // (A PDF made elsewhere, in a browser that shows none in a page: a tab of its own.)
            let c = area.center() - egui::vec2(0.0, 50.0);
            theme::file_art(ui.painter(), Rect::from_center_size(c, egui::vec2(110.0, 110.0)), Kind::Pdf, "pdf", &pal);
            ui.painter().text(c + egui::vec2(0.0, 84.0), Align2::CENTER_CENTER, t("Your browser shows this in a tab of its own."), font(14.5), pal.subtle);
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_center_size(c + egui::vec2(0.0, 130.0), egui::vec2(250.0, 36.0))));
            if primary_button(&mut child, t("Open in a new tab"), Some(Icon::Open), Some(250.0)).clicked() {
                net::open_tab(&p.src);
            }
            return;
        }
        if p.cant_play {
            return self.cant_play_card(ui, e, p, area);
        }
        let tracks = (p.tracks_waiting == 0 && !p.tracks.is_empty()).then(|| tracks_json(&p.tracks));
        let rect = match p.shows {
            Shows::Video | Shows::Pdf => area,
            Shows::Sound => self.sound_around(ui, e, area),
        };
        self.media.claim = Some(Claim { shows: p.shows, src: p.src.clone(), poster: p.poster.clone(), title: e.name.clone(), autoplay: p.autoplay, rect, tracks });
    }

    /// Around the sound player: the cover (or the kind's picture), the name, and "Play the folder". The
    /// player's own bar goes where this returns.
    fn sound_around(&mut self, ui: &mut egui::Ui, e: &Entry, area: Rect) -> Rect {
        let pal = self.pal;
        let width = (area.width() - 48.0).clamp(160.0, 560.0);
        let art = (area.height() - 230.0).clamp(60.0, 150.0);
        let top = area.center().y - (art + 130.0) / 2.0;
        let art_rect = Rect::from_center_size(egui::pos2(area.center().x, top + art / 2.0), egui::vec2(art, art));
        match self.thumbs.get(e) {
            Some(tex) => crate::views::paint_texture(ui, &tex, art_rect, true, 14),
            None => theme::file_art(ui.painter(), art_rect, Kind::Audio, &model::ext_of(&e.name), &pal),
        }
        let g = elided(ui.painter(), &e.name, font(15.5), pal.text, width);
        let name_y = art_rect.max.y + 22.0;
        ui.painter().galley(egui::pos2(area.center().x - g.size().x / 2.0, name_y - g.size().y / 2.0), g, pal.text);
        let bar = Rect::from_center_size(egui::pos2(area.center().x, name_y + 44.0), egui::vec2(width, 54.0));
        // The switch under it: when one ends, the next of the folder's sound files starts.
        let row = Rect::from_center_size(egui::pos2(area.center().x, bar.max.y + 28.0), egui::vec2(width.min(290.0), 32.0));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(row));
        let on = browser::play_folder();
        if let Some(now) = switch_row(&mut child, t("Play the folder"), on, &pal) {
            browser::set_play_folder(now);
        }
        bar
    }

    /// "This browser can't play this kind of file." with Download and, when the server can, a playable copy.
    fn cant_play_card(&mut self, ui: &mut egui::Ui, e: &Entry, p: &mut Player, area: Rect) {
        let pal = self.pal;
        let c = area.center() - egui::vec2(0.0, 60.0);
        theme::file_art(ui.painter(), Rect::from_center_size(c, egui::vec2(110.0, 110.0)), e.kind, &model::ext_of(&e.name), &pal);
        let text_width = (area.width() - 40.0).max(120.0);
        let said = if p.playing_copy { t("This browser can't play this file, not even its playable copy.") } else { t("This browser can't play this kind of file.") };
        let g = ui.painter().layout(said.to_string(), font(14.5), pal.subtle, text_width);
        ui.painter().galley(egui::pos2(c.x - g.size().x / 2.0, c.y + 74.0), g.clone(), pal.subtle);
        let mut y = c.y + 74.0 + g.size().y + 18.0;
        let copy = p.copy.clone();
        let making = copy.as_ref().is_some_and(|s| s.state == Making::Making);
        let can_copy = !p.playing_copy && copy.as_ref().is_some_and(|s| s.can) && !making;
        let buttons = usize::from(self.may().download) + usize::from(can_copy);
        // (Two buttons meet in the middle, one stands there alone.)
        let half = (text_width / 2.0 - 5.0).max(60.0);
        if self.may().download {
            let slot = if can_copy { Rect::from_min_size(egui::pos2(c.x - 5.0 - half, y), egui::vec2(half, 36.0)) } else { Rect::from_center_size(egui::pos2(c.x, y + 18.0), egui::vec2(220.0f32.min(text_width), 36.0)) };
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(slot).layout(egui::Layout::right_to_left(egui::Align::Center)));
            let download = if can_copy { soft_button(&mut child, t("Download"), Some(Icon::Download), &pal, false) } else { primary_button(&mut child, t("Download"), Some(Icon::Download), Some(slot.width())) };
            if download.clicked() {
                self.actions.push(crate::app::Action::SaveCopy(vec![e.path.clone()]));
            }
        }
        if can_copy {
            let slot = if self.may().download { Rect::from_min_size(egui::pos2(c.x + 5.0, y), egui::vec2(half, 36.0)) } else { Rect::from_center_size(egui::pos2(c.x, y + 18.0), egui::vec2(260.0f32.min(text_width), 36.0)) };
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(slot).layout(egui::Layout::left_to_right(egui::Align::Center)));
            let failed = copy.as_ref().is_some_and(|s| s.state == Making::Failed);
            let label = if failed { t("Try again") } else { t("Make a playable copy") };
            if primary_button(&mut child, label, None, None).on_hover_text(t("The server makes a copy this browser plays and keeps it for a while. The file itself isn't changed.")).clicked() {
                self.make_playable(&e.path, p);
            }
        }
        if buttons > 0 {
            y += 50.0;
        }
        // How the copy stands, or why none is made.
        let line = match &copy {
            Some(s) if s.state == Making::Making => {
                let bar = Rect::from_center_size(egui::pos2(c.x, y + 4.0), egui::vec2(text_width.min(320.0), 6.0));
                ui.painter().rect_filled(bar, CornerRadius::same(3), pal.border);
                if let Some(d) = s.done {
                    let done = Rect::from_min_size(bar.min, egui::vec2(bar.width() * d.clamp(0.0, 1.0), bar.height()));
                    ui.painter().rect_filled(done, CornerRadius::same(3), pal.accent);
                }
                y += 18.0;
                ui.ctx().request_repaint_after(web_time::Duration::from_millis(500));
                Some(match s.done {
                    Some(d) => crate::lang::tf("Making a playable copy… {percent}%", &[("percent", &((d * 100.0).round() as u32))]),
                    None => t("Making a playable copy…").to_string(),
                })
            }
            Some(s) if !s.said.is_empty() && !p.playing_copy => Some(s.said.clone()),
            _ => None,
        };
        if let Some(line) = line {
            let g = ui.painter().layout(line, font(12.5), pal.faint, text_width);
            ui.painter().galley(egui::pos2(c.x - g.size().x / 2.0, y), g, pal.faint);
        }
        if !self.may().download && !can_copy && !making {
            let g = ui.painter().layout(t("You may not download files. Ask an admin.").to_string(), font(12.5), pal.faint, text_width);
            ui.painter().galley(egui::pos2(c.x - g.size().x / 2.0, y + 22.0), g, pal.faint);
        }
    }

    /// At the end of every frame: the overlay follows what the viewer claimed, and what the browser said is
    /// taken in (a file it can't play, the end of one, Esc pressed in it).
    pub fn media_frame(&mut self, ctx: &egui::Context) {
        if !self.media.woken {
            self.media.woken = true;
            browser::wake_with(ctx);
        }
        for (src, what) in browser::news() {
            self.media_heard(&src, &what);
        }
        let Some(c) = self.media.claim.take() else {
            if self.media.told.take().is_some() {
                browser::close();
                self.media.told_box = None;
                self.media.told_tracks = None;
            }
            return;
        };
        let open = serde_json::json!({ "kind": c.shows.word(), "src": c.src, "poster": c.poster, "title": c.title, "autoplay": c.autoplay }).to_string();
        if self.media.told.as_deref() != Some(open.as_str()) {
            browser::open(&open);
            self.media.told = Some(open);
            self.media.told_box = None;
            self.media.told_tracks = None;
        }
        let hidden = self.dialog.is_some() || egui::Popup::is_any_open(ctx) || ctx.input(|i| !i.raw.hovered_files.is_empty());
        let covers: Vec<Rect> = ctx.memory(|m| COVERS.iter().filter(|(id, order)| m.areas().is_visible(&egui::LayerId::new(*order, egui::Id::unique(*id)))).filter_map(|(id, _)| m.area_rect(egui::Id::unique(*id))).collect());
        let b = if hidden { None } else { place(c.rect, &covers, ctx.zoom_factor()) };
        if self.media.told_box != Some(b) {
            browser::put(b);
            self.media.told_box = Some(b);
        }
        if let Some(tracks) = c.tracks {
            if self.media.told_tracks.as_deref() != Some(c.src.as_str()) {
                browser::tracks(&c.src, &tracks);
                self.media.told_tracks = Some(c.src.clone());
            }
        }
        // (Toasts come and go, and the uploads card grows: the place is looked at again now and then.)
        if !covers.is_empty() {
            ctx.request_repaint_after(web_time::Duration::from_millis(250));
        }
    }

    fn media_heard(&mut self, src: &str, what: &str) {
        let Some(v) = self.viewer.as_mut() else { return };
        let at = v.entry.path.clone();
        let ViewContent::Media(p) = &mut v.content else { return };
        if p.src != src {
            return;
        }
        match what {
            "failed" if p.shows != Shows::Pdf => {
                p.cant_play = true;
                if p.copy.is_none() && !p.playing_copy {
                    self.ask_playable(&at);
                }
            }
            "ended" if p.shows == Shows::Sound && browser::play_folder() => {
                let files: Vec<Entry> = self.items.iter().filter(|x| !x.is_dir).cloned().collect();
                let Some(i) = files.iter().position(|x| x.path == at) else { return };
                if let Some(next) = files[i + 1..].iter().find(|x| x.kind == Kind::Audio && fileflop_shared::endings::of(&x.name).shown_as.is_some()).cloned() {
                    self.media.autoplay_next = true;
                    self.selection.clear();
                    self.selection.insert(next.path.clone());
                    self.open_viewer(next);
                }
            }
            "escape" => self.viewer = None,
            _ => {}
        }
    }
}

/// Whether this file is shown in the viewer by the overlay: a video, sound file or PDF, where it works.
pub fn shown_here(e: &Entry) -> bool {
    let shows = match e.kind {
        Kind::Video => Shows::Video,
        Kind::Audio => Shows::Sound,
        Kind::Pdf => Shows::Pdf,
        _ => return false,
    };
    browser::can(shows)
}

/// Whether space plays and pauses the player of the viewer, instead of closing it.
pub fn plays(v: Option<&crate::app::Viewer>) -> bool {
    v.is_some_and(|v| matches!(&v.content, ViewContent::Media(p) if p.plays()))
}

/// Plays or pauses what the overlay plays.
pub fn toggle() {
    browser::toggle();
}

fn tracks_json(tracks: &[Track]) -> String {
    let all: Vec<serde_json::Value> = tracks
        .iter()
        .map(|t| serde_json::json!({ "label": t.label, "lang": t.lang, "cues": t.cues.iter().map(|c| serde_json::json!([c.start, c.end, c.text])).collect::<Vec<_>>() }))
        .collect();
    serde_json::Value::Array(all).to_string()
}

// ───────────────────────── the browser's part (static/start.js) ─────────────────────────

#[cfg(target_arch = "wasm32")]
mod browser {
    use super::{CssBox, Shows};
    use wasm_bindgen::closure::Closure;
    use wasm_bindgen::{JsCast, JsValue};

    fn function(name: &str) -> Option<js_sys::Function> {
        let w = web_sys::window()?;
        js_sys::Reflect::get(&w, &JsValue::from_str(name)).ok()?.dyn_into::<js_sys::Function>().ok()
    }

    fn call(name: &str, args: &[JsValue]) -> Option<JsValue> {
        let f = function(name)?;
        let a: js_sys::Array = args.iter().collect();
        f.apply(&JsValue::NULL, &a).ok()
    }

    /// The script can lay the element over the page; for a PDF, the browser also shows PDFs in a page.
    pub fn can(shows: Shows) -> bool {
        if function("fileflopMedia").is_none() {
            return false;
        }
        if shows != Shows::Pdf {
            return true;
        }
        let Some(w) = web_sys::window() else { return false };
        let viewer = js_sys::Reflect::get(&w.navigator(), &JsValue::from_str("pdfViewerEnabled")).ok();
        // (A browser that doesn't say is tried: most show PDFs.)
        viewer.is_none_or(|v| v.as_bool() != Some(false))
    }

    pub fn shot_cant() -> bool {
        false
    }

    pub fn open(said: &str) {
        call("fileflopMedia", &[JsValue::from_str(said)]);
    }

    pub fn close() {
        call("fileflopMedia", &[JsValue::NULL]);
    }

    pub fn put(b: Option<CssBox>) {
        match b {
            Some(b) => call("fileflopMediaBox", &[b.left.into(), b.top.into(), b.width.into(), b.height.into(), true.into()]),
            None => call("fileflopMediaBox", &[0.into(), 0.into(), 0.into(), 0.into(), false.into()]),
        };
    }

    pub fn tracks(src: &str, said: &str) {
        call("fileflopMediaTracks", &[JsValue::from_str(src), JsValue::from_str(said)]);
    }

    pub fn toggle() {
        call("fileflopMediaDo", &[JsValue::from_str("toggle")]);
    }

    /// What the browser said since the last frame: (the address it was about, what happened).
    pub fn news() -> Vec<(String, String)> {
        let Some(said) = call("fileflopMediaNews", &[]).and_then(|v| v.as_string()) else { return Vec::new() };
        serde_json::from_str(&said).unwrap_or_default()
    }

    /// The script wakes the page when it has news (no frame is drawn otherwise while nothing moves).
    pub fn wake_with(ctx: &egui::Context) {
        let Some(w) = web_sys::window() else { return };
        let ctx = ctx.clone();
        let wake = Closure::<dyn Fn()>::new(move || ctx.request_repaint());
        let _ = js_sys::Reflect::set(&w, &JsValue::from_str("fileflopMediaWake"), wake.as_ref());
        // (It lives as long as the page.)
        wake.forget();
    }

    fn storage() -> Option<JsValue> {
        let w = web_sys::window()?;
        js_sys::Reflect::get(&w, &JsValue::from_str("localStorage")).ok().filter(|s| !s.is_null() && !s.is_undefined())
    }

    /// "Play the folder", kept in this browser (a convenience of the one who looks, like the volume).
    pub fn play_folder() -> bool {
        let got = storage().and_then(|s| {
            let f = js_sys::Reflect::get(&s, &JsValue::from_str("getItem")).ok()?.dyn_into::<js_sys::Function>().ok()?;
            f.call1(&s, &JsValue::from_str("fileflop-play-folder")).ok()?.as_string()
        });
        got.as_deref() != Some("0")
    }

    pub fn set_play_folder(on: bool) {
        let Some(s) = storage() else { return };
        if let Some(f) = js_sys::Reflect::get(&s, &JsValue::from_str("setItem")).ok().and_then(|f| f.dyn_into::<js_sys::Function>().ok()) {
            let _ = f.call2(&s, &JsValue::from_str("fileflop-play-folder"), &JsValue::from_str(if on { "1" } else { "0" }));
        }
    }
}

/// Outside the browser (the picture program) there is no overlay: the file opens in a tab of its own, as before.
/// `FILEFLOP_SHOT_MEDIA=1` draws what is around the player (sound) and `=cant` the card of a file that can't be
/// played, for pictures of them.
#[cfg(not(target_arch = "wasm32"))]
mod browser {
    use super::{CssBox, Shows};
    use std::cell::Cell;

    thread_local! {
        static PLAY_FOLDER: Cell<bool> = const { Cell::new(true) };
    }

    pub fn can(_: Shows) -> bool {
        std::env::var("FILEFLOP_SHOT_MEDIA").is_ok_and(|v| !v.is_empty() && v != "0")
    }
    pub fn shot_cant() -> bool {
        std::env::var("FILEFLOP_SHOT_MEDIA").as_deref() == Ok("cant")
    }
    pub fn open(_: &str) {}
    pub fn close() {}
    pub fn put(_: Option<CssBox>) {}
    pub fn tracks(_: &str, _: &str) {}
    pub fn toggle() {}
    pub fn news() -> Vec<(String, String)> {
        Vec::new()
    }
    pub fn wake_with(_: &egui::Context) {}
    pub fn play_folder() -> bool {
        PLAY_FOLDER.with(|p| p.get())
    }
    pub fn set_play_folder(on: bool) {
        PLAY_FOLDER.with(|p| p.set(on));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_element_goes_where_the_content_is() {
        let content = Rect::from_min_max(egui::pos2(18.0, 70.0), egui::pos2(1262.0, 786.0));
        assert_eq!(place(content, &[], 1.0), Some(CssBox { left: 18.0, top: 70.0, width: 1244.0, height: 716.0 }));
        // The page zoomed: points are more CSS pixels.
        assert_eq!(place(content, &[], 1.5), Some(CssBox { left: 27.0, top: 105.0, width: 1866.0, height: 1074.0 }));
        // A toast at the foot: the element ends above it.
        let toast = Rect::from_min_max(egui::pos2(500.0, 740.0), egui::pos2(780.0, 778.0));
        assert_eq!(place(content, &[toast], 1.0), Some(CssBox { left: 18.0, top: 70.0, width: 1244.0, height: 670.0 }));
        // The uploads card at the right foot: what is left beside it is bigger than what is above it.
        let card = Rect::from_min_max(egui::pos2(900.0, 300.0), egui::pos2(1264.0, 790.0));
        assert_eq!(place(content, &[card], 1.0), Some(CssBox { left: 18.0, top: 70.0, width: 882.0, height: 716.0 }));
        // Something elsewhere changes nothing.
        let far = Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(100.0, 40.0));
        assert_eq!(place(content, &[far], 1.0), place(content, &[], 1.0));
        // Too little left, or too small a window: hidden.
        let all = content.expand(5.0);
        assert_eq!(place(content, &[all], 1.0), None);
        assert_eq!(place(Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(100.0, 30.0)), &[], 1.0), None);
    }

    #[test]
    fn subtitles_are_read_from_srt_and_vtt() {
        let srt = "\u{feff}1\r\n00:00:01,000 --> 00:00:03,500\r\n<i>Hello</i>\r\nthere\r\n\r\n2\r\n00:01:02,250 --> 00:01:04,000\r\n{\\an8}Up here\r\n\r\n3\r\nbroken --> line\r\nNo\r\n\r\n4\r\n00:00:09,000 --> 00:00:08,000\r\nBackwards\r\n";
        let cues = parse_subtitles(srt);
        assert_eq!(cues, vec![Cue { start: 1.0, end: 3.5, text: "<i>Hello</i>\nthere".into() }, Cue { start: 62.25, end: 64.0, text: "Up here".into() }]);
        let vtt = "WEBVTT - a film\n\nNOTE what this is\n\nSTYLE\n::cue { color: red }\n\nintro\n00:05.000 --> 00:07.000 align:start position:10%\nShort form\n\n01:00:00.000 --> 01:00:01.000\nAn hour in\n";
        let cues = parse_subtitles(vtt);
        assert_eq!(cues, vec![Cue { start: 5.0, end: 7.0, text: "Short form".into() }, Cue { start: 3600.0, end: 3601.0, text: "An hour in".into() }]);
        assert!(parse_subtitles("not subtitles at all").is_empty());
        assert_eq!(time_of("00:61:00.000"), None);
        assert_eq!(time_of("-1:00:00.000"), None);
    }

    #[test]
    fn subtitles_beside_a_video_are_found_by_name() {
        let names: Vec<String> = ["film.mp4", "film.srt", "film.en.vtt", "film.de.srt", "film 2.srt", "other.vtt", "film.txt", "film.a b.srt"].iter().map(|s| s.to_string()).collect();
        assert_eq!(subtitles_beside("film.mp4", &names), vec![("film.de.srt".into(), "de".into()), ("film.en.vtt".into(), "en".into()), ("film.srt".into(), String::new())]);
        assert!(subtitles_beside("noending", &names).is_empty());
    }

    #[test]
    fn only_fileflops_own_addresses_are_shown_as_pdf() {
        assert!(own_address("/api/file?root=home&path=%2Fa.pdf&mode=inline"));
        for bad in ["https://example.com/a.pdf", "//example.com/api/a.pdf", "/api//example.com", "javascript:alert(1)", "/s/token/a.pdf", "/api/a\\b", "/api/a b"] {
            assert!(!own_address(bad), "{bad}");
            assert!(matches!(show_pdf(bad), ViewContent::Nothing(_)), "{bad}");
        }
        assert!(matches!(show_pdf("/api/file?root=home&path=%2Fa.pdf&mode=inline"), ViewContent::Media(p) if p.shows == Shows::Pdf));
    }
}
