//! The control panel's page about e-mail: the mail server, "Send a test mail", and the mail log.

use super::draft::Draft;
use crate::lang::{t, tf, tl};
use crate::app::FileflopApp;
use crate::icons::Icon;
use crate::theme::font;
use crate::widgets::*;
use eframe::egui::{self, Align, Layout, RichText, Ui};
use fileflop_shared::api::{AdminOp, MailLogEntry, MailSecurity, MailSettings, MailView};
use fileflop_shared::env::*;

pub const PAGE: super::Page = super::Page {
    id: "mail", title: tl("E-mail"), line: tl("Mail server, notification mails, and a log of what was sent."), icon: Icon::Mail, draw: FileflopApp::mail_page,
    kind: super::Kind::Cards,
    words: &[
        (tl("Mail server (SMTP)"), &[tl("Send notification mails"), tl("Mail server"), tl("Port"), tl("Security"), "STARTTLS", "SSL/TLS", tl("Username"), tl("Password"), tl("From address"), tl("From name"), tl("Address for links")]),
        (tl("Send a test mail"), &[]),
        (tl("Mail log"), &[]),
    ],
    env: &[(tl("Mail server (SMTP)"), MAIL)],
    tag: None,
    unsaved: Some(super::Unsaved { dirty: |app| app.forms.mail.dirty(), failed: |app| app.forms.mail.failed(), save: FileflopApp::save_mail, discard: |app| {
        app.forms.mail.discard();
        app.forms.mail.note = None;
    } }),
};

/// The mail log is asked again after this long while the page is shown.
const LOG_AGAIN: f64 = 30.0;

/// What is typed on the E-mail page, and the mail log as it came.
#[derive(Default)]
pub struct MailForm {
    pub settings: MailSettings,
    /// The port as typed; empty: the usual one.
    pub port: String,
    /// The password as typed; empty: keep the one there is.
    pub password: String,
    pub note: Option<(String, bool)>,
    pub trying: bool,
    pub try_note: Option<(String, bool)>,
    pub log: Vec<MailLogEntry>,
    pub log_at: Option<f64>,
    pub log_error: Option<String>,
    /// The log came at least once.
    pub log_seen: bool,
    /// The settings and the port as the server has them.
    pub saved: Option<(MailSettings, String)>,
}

impl Draft for MailForm {
    type Snap = (MailSettings, String);
    fn snap(&self) -> (MailSettings, String) {
        (self.settings.clone(), self.port.clone())
    }
    fn put(&mut self, s: (MailSettings, String)) {
        (self.settings, self.port) = s;
    }
    fn saved(&self) -> Option<&(MailSettings, String)> {
        self.saved.as_ref()
    }
    fn set_saved(&mut self, s: (MailSettings, String)) {
        self.saved = Some(s);
    }
    fn secret(&self) -> &str {
        &self.password
    }
    fn clear_secret(&mut self) {
        self.password.clear();
    }
}

impl MailForm {
    pub fn load_view(&mut self, v: &MailView) {
        let port = if v.settings.port == 0 { String::new() } else { v.settings.port.to_string() };
        self.load((v.settings.clone(), port));
    }
    /// The last save was refused.
    pub fn failed(&self) -> bool {
        self.dirty() && self.note.as_ref().is_some_and(|n| n.1)
    }
    fn to_send(&self) -> Result<MailSettings, String> {
        let mut s = self.settings.clone();
        s.port = if self.port.trim().is_empty() { 0 } else { self.port.trim().parse().map_err(|_| t("The port is a number, like 465 or 587.").to_string())? };
        s.password = if self.password.is_empty() { None } else { Some(self.password.clone()) };
        Ok(s)
    }
}

fn security_key(s: MailSecurity) -> &'static str {
    match s {
        MailSecurity::Tls => "tls",
        MailSecurity::StartTls => "starttls",
        MailSecurity::None => "none",
    }
}

impl FileflopApp {
    fn mail_page(&mut self, ui: &mut Ui) {
        super::panel_cards(ui, self, |app, ui| app.mail_settings_card(ui), |app, ui| {
            app.mail_test_card(ui);
            ui.add_space(10.0);
            app.mail_log_card(ui);
        });
    }

    fn mail_settings_card(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let has_password = self.admin.mail.has_password;
        let default_url = self.admin.mail.default_url.clone();
        let env = self.admin.env.clone();
        card(ui, &pal, |ui| {
            ui.set_min_width(ui.available_width());
            let on = self.admin.mail.settings.enabled;
            caption_tag(ui, t("Mail server (SMTP)"), Some(if on { (t("On"), pal.good) } else { (t("Off"), pal.subtle) }), &pal);
            ui.add_space(4.0);
            env_banner(ui, &env, MAIL, &pal);
            small(ui, t("Fileflop mails people when a folder is shared with them, when someone comments on their files, and a week before their account expires. Only people with an e-mail address get mails, and each of them can switch these off in My settings."), &pal);
            ui.add_space(4.0);
            let f = &mut self.forms.mail;
            env_check(ui, &env, MAIL_ENABLED, &mut f.settings.enabled, t("Send notification mails"), &pal);
            ui.add_space(2.0);
            ui.columns(2, |cols| {
                env_field(&mut cols[0], &env, MAIL_HOST, t("Mail server"), &mut f.settings.host, false, "mail.example.com", &pal);
                let usual = match f.settings.security {
                    MailSecurity::Tls => "465",
                    MailSecurity::StartTls => "587",
                    MailSecurity::None => "25",
                };
                env_field(&mut cols[1], &env, MAIL_PORT, t("Port (empty: the default)"), &mut f.port, false, usual, &pal);
            });
            ui.add_space(4.0);
            let choices = [("tls", "SSL/TLS"), ("starttls", "STARTTLS"), ("none", t("None"))];
            match env.lock(MAIL_SECURITY) {
                Some(tip) => {
                    let shown = choices.iter().find(|(k, _)| *k == security_key(f.settings.security)).map(|(_, l)| *l).unwrap_or_default();
                    locked_field(ui, t("Security"), shown, false, set_var(&env, MAIL_SECURITY), &tip, &pal);
                }
                None => {
                    ui.label(RichText::new(t("Security")).font(font(12.5)).color(pal.subtle));
                    if let Some(k) = segmented(ui, &choices, security_key(f.settings.security), &pal) {
                        f.settings.security = match k.as_str() {
                            "starttls" => MailSecurity::StartTls,
                            "none" => MailSecurity::None,
                            _ => MailSecurity::Tls,
                        };
                        // A port that was the usual one of another choice follows the choice (empty: its default).
                        if matches!(f.port.trim(), "465" | "587" | "25") {
                            f.port.clear();
                        }
                    }
                    // The commonest mistake: the port of one with the security of the other.
                    match (f.port.trim(), f.settings.security) {
                        ("465", MailSecurity::StartTls) => note(ui, t("Port 465 usually wants SSL/TLS, not STARTTLS."), true, &pal),
                        ("587", MailSecurity::Tls) | ("25", MailSecurity::Tls) => note(ui, t("That port usually wants STARTTLS, not SSL/TLS."), true, &pal),
                        _ => {}
                    }
                    small(ui, t("SSL/TLS (often just called SSL) on port 465, or STARTTLS on port 587. None is only allowed to a mail server on this computer (127.0.0.1 or localhost)."), &pal);
                }
            }
            ui.add_space(2.0);
            ui.columns(2, |cols| {
                env_field(&mut cols[0], &env, MAIL_USER, t("Username (empty: none)"), &mut f.settings.user, false, "fileflop@example.com", &pal);
                env_field(&mut cols[1], &env, MAIL_PASSWORD, t("Password"), &mut f.password, true, if has_password { t("Saved. Type to replace it.") } else { "" }, &pal);
            });
            ui.columns(2, |cols| {
                env_field(&mut cols[0], &env, MAIL_FROM_ADDRESS, t("From address"), &mut f.settings.from_address, false, "fileflop@example.com", &pal);
                env_field(&mut cols[1], &env, MAIL_FROM_NAME, t("From name"), &mut f.settings.from_name, false, "Fileflop", &pal);
            });
            env_field(ui, &env, MAIL_PUBLIC_URL, t("Address for links (empty: the one Fileflop was started with)"), &mut f.settings.public_url, false, &default_url, &pal);
            if let Some((text, bad)) = &f.note {
                note(ui, text, *bad, &pal);
            }
            if !env.all(MAIL) {
                ui.add_space(6.0);
                if ui.add_enabled_ui(f.dirty(), |ui| primary_button(ui, t("Save"), None, None)).inner.clicked() {
                    self.save_mail();
                }
            }
        });
    }

    fn save_mail(&mut self) {
        let f = &mut self.forms.mail;
        let sent = f.snap();
        let secret_sent = f.password.clone();
        match f.to_send() {
            Err(e) => f.note = Some((e, true)),
            Ok(s) => self.admin_op(AdminOp::SaveMail(s), move |app, r| match r {
                Ok(()) => {
                    app.forms.mail.sent(sent, &secret_sent);
                    app.forms.mail.note = Some((t("Saved").into(), false));
                }
                Err(e) => app.forms.mail.note = Some((e, true)),
            }),
        }
    }

    /// "Send a test mail", with the settings typed, saved or not.
    fn mail_test_card(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let my_address = self.user.as_ref().and_then(|me| self.admin.users.iter().find(|u| u.id == me.id)).map(|u| u.email.trim().to_string()).unwrap_or_default();
        card(ui, &pal, |ui| {
            ui.set_min_width(ui.available_width());
            caption(ui, t("Send a test mail"), &pal);
            ui.add_space(4.0);
            if my_address.is_empty() {
                small(ui, t("With the mail server's settings, saved or not, to your own address. You have none yet: add yours under Users."), &pal);
            } else {
                small(ui, &tf("With the mail server's settings, saved or not, to your own address ({address}). It can take up to a minute: some mail servers are slow to answer.", &[("address", &my_address)]), &pal);
            }
            let f = &mut self.forms.mail;
            if let Some((text, bad)) = &f.try_note {
                note(ui, text, *bad, &pal);
            }
            ui.add_space(4.0);
            if f.trying {
                ui.spinner();
            } else if soft_button(ui, t("Send a test mail"), Some(Icon::Mail), &pal, false).clicked() {
                match f.to_send() {
                    Err(e) => f.try_note = Some((e, true)),
                    Ok(s) => {
                        f.trying = true;
                        f.try_note = None;
                        self.post("/api/mail-try", &s, |app, r: Result<String, String>| {
                            let f = &mut app.forms.mail;
                            f.trying = false;
                            f.log_at = None;
                            f.try_note = Some(match r {
                                Ok(text) => {
                                    let good = text.starts_with("Sent");
                                    (text, !good)
                                }
                                Err(e) => (e, true),
                            });
                        });
                    }
                }
            }
        });
    }

    /// Asks for the mail log when it is due (the start page asks too).
    pub(super) fn mail_log_due(&mut self, now: f64) {
        let due = self.forms.mail.log_at.map(|t| now - t > LOG_AGAIN).unwrap_or(true);
        if due {
            self.forms.mail.log_at = Some(now);
            self.get("/api/mail-log".into(), |app, r: Result<Vec<MailLogEntry>, String>| match r {
                Ok(v) => {
                    app.forms.mail.log = v;
                    app.forms.mail.log_seen = true;
                    app.forms.mail.log_error = None;
                }
                Err(e) => app.forms.mail.log_error = Some(e),
            });
        }
    }

    fn mail_log_card(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        self.mail_log_due(ui.input(|i| i.time));
        let f = &self.forms.mail;
        card(ui, &pal, |ui| {
            ui.set_min_width(ui.available_width());
            // (The newest first: when it failed, that is said where it is seen first.)
            let failed = f.log.first().is_some_and(|e| !e.sent);
            caption_tag(ui, t("Mail log"), failed.then_some((t("Last mail failed"), pal.danger)), &pal);
            ui.add_space(4.0);
            if let Some(e) = &f.log_error {
                note(ui, e, true, &pal);
            } else if f.log.is_empty() {
                small(ui, t("No mails yet."), &pal);
            }
            // In a wide page one line a mail, in columns: when, to whom, which kind, and how it went.
            let columns = ui.available_width() >= 560.0;
            if columns && !f.log.is_empty() {
                ui.spacing_mut().item_spacing.y = 0.0;
                // The names of the columns, where each row has them.
                let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 24.0), egui::Sense::hover());
                for (x, name) in [(0.0, t("When")), (122.0, t("To")), (244.0, t("Kind of mail")), (414.0, t("Result"))] {
                    ui.painter().text(egui::Pos2::new(r.min.x + x, r.center().y), egui::Align2::LEFT_CENTER, name, font(12.0), pal.faint);
                }
                ui.painter().hline(r.x_range(), r.max.y, egui::Stroke::new(1.0, pal.border));
            }
            for (i, e) in f.log.iter().enumerate() {
                if columns {
                    let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 30.0), egui::Sense::hover());
                    if !ui.is_rect_visible(rect) {
                        continue;
                    }
                    let p = ui.painter();
                    if resp.hovered() {
                        p.rect_filled(rect.expand2(egui::vec2(6.0, 0.0)), egui::CornerRadius::same(6), pal.hover);
                    } else {
                        p.hline(rect.x_range(), rect.bottom(), egui::Stroke::new(1.0, pal.border.gamma_multiply(0.5)));
                    }
                    let y = rect.center().y;
                    let at = |x: f32, text: &str, size: f32, ink, width: f32| {
                        let g = elided(p, text, font(size), ink, width);
                        let w = g.size().x;
                        p.galley(egui::Pos2::new(x, y - g.size().y / 2.0), g, ink);
                        w
                    };
                    let time = fileflop_shared::model::human_time(e.at);
                    let who = if e.who.is_empty() { t("(removed)") } else { e.who.as_str() };
                    at(rect.min.x, &time, 12.5, pal.subtle, 112.0);
                    at(rect.min.x + 122.0, who, 13.0, pal.text, 112.0);
                    let left = rect.min.x + 244.0;
                    at(left, e.kind.label(), 13.0, pal.text, 160.0);
                    let (text, ink) = if e.sent { (t("Sent").to_string(), pal.good) } else if e.why.is_empty() { (t("Failed").to_string(), pal.danger) } else { (tf("Failed: {why}", &[("why", &e.why)]), pal.danger) };
                    let x = left + 170.0;
                    at(x, &text, 12.5, ink, rect.max.x - x);
                    resp.on_hover_text(format!("{time}  ·  {who}  ·  {}\n{text}", e.kind.label()));
                    continue;
                }
                if i > 0 {
                    menu_line(ui, &pal);
                }
                ui.add_space(3.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let time = fileflop_shared::model::human_time(e.at);
                    let room = ui.available_width() - text_width(ui.painter(), &time, font(12.5)) - 12.0;
                    ui.allocate_ui_with_layout(egui::vec2(room.max(60.0), 20.0), Layout::left_to_right(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        let who = if e.who.is_empty() { t("(removed)") } else { e.who.as_str() };
                        ui.add(egui::Label::new(RichText::new(who).font(font(13.5)).strong().color(pal.text)).truncate());
                        ui.add(egui::Label::new(RichText::new(e.kind.label()).font(font(13.5)).color(pal.text)).truncate());
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(RichText::new(time).font(font(12.5)).color(pal.subtle));
                    });
                });
                let (text, color) = if e.sent { (t("Sent").to_string(), pal.good) } else if e.why.is_empty() { (t("Failed").to_string(), pal.danger) } else { (tf("Failed: {why}", &[("why", &e.why)]), pal.danger) };
                ui.label(RichText::new(text).font(font(12.5)).color(color));
                ui.add_space(3.0);
            }
            ui.add_space(10.0);
            small(ui, &tf("The last {n} mails, newest first. Only who, which kind and whether it went are kept, never the address or the text.", &[("n", &fileflop_shared::api::MAIL_LOG_SHOWN)]), &pal);
        });
    }
}
