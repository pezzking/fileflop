//! All the pages of an Apple Pages, Numbers or Keynote file (plan 054): the viewer shows the picture of its
//! first page as before, and asks the server for a PDF of all of it (`/api/as-pdf`, made by LibreOffice,
//! kept on the server). Once it is there, a line under the picture says what it is and a button opens it
//! where PDFs are shown (a tab of the browser's own: a tab opened after an answer arrived would be blocked,
//! so the button waits for the PDF, never the other way round). When it can't be made, the line says why
//! and the picture and the download stay. Which files: the table of endings (`as_pdf`), and only while
//! LibreOffice is there and on.

use crate::app::FileflopApp;
use crate::icons::Icon;
use crate::lang::t;
use crate::model::Entry;
use crate::net;
use crate::theme::font;
use crate::widgets::*;
use eframe::egui::{self, Rect, RichText, Ui};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// Counts the files asked about, so only the newest one's asking goes on.
static ASKING: AtomicU64 = AtomicU64::new(0);

/// Where the PDF of a file is.
#[derive(Clone, Debug, PartialEq)]
pub enum Made {
    /// Being made (or asked about).
    Asking,
    Ready,
    /// Not made: the server's reason (`none`, `big`, `slow`, `failed`).
    Failed(String),
}

/// The band under the picture: its height.
const BAND: f32 = 48.0;

impl FileflopApp {
    /// LibreOffice is there and an admin lets it be used.
    pub fn libreoffice_on(&self) -> bool {
        self.state.as_ref().is_some_and(|s| s.helpers.iter().any(|h| h.key == "soffice" && h.found) && s.server.helper_allowed("soffice"))
    }

    /// This file is shown in full as a PDF (the table says so, and LibreOffice can make it).
    pub fn shows_as_pdf(&self, e: &Entry) -> bool {
        !e.is_dir && fileflop_shared::endings::of(&e.name).as_pdf && self.libreoffice_on()
    }

    /// The address of the PDF of a file (the one place it is written, so another way of showing PDFs can take it).
    fn as_pdf_url(&self, path: &Path, ask: bool) -> String {
        let (root, path) = self.read_at(path);
        if ask {
            net::url("/api/as-pdf", &[("root", &root), ("path", &path), ("ask", "1")])
        } else {
            net::url("/api/as-pdf", &[("root", &root), ("path", &path)])
        }
    }

    /// Asks the server for the PDF of the file being looked at, again while it is being made.
    pub fn ask_as_pdf(&mut self, e: &Entry) {
        let path = e.path.clone();
        self.as_pdf = Some((path.clone(), Made::Asking));
        // (Only the newest file's asking goes on: stepping to the next file ends the one before.)
        let turn = ASKING.fetch_add(1, Ordering::Relaxed) + 1;
        let url = self.as_pdf_url(&path, true);
        let later = self.later();
        net::spawn(async move {
            #[derive(serde::Deserialize)]
            struct Said {
                state: String,
                #[serde(default)]
                why: Option<String>,
            }
            // (The server stops LibreOffice after two minutes; past that, waiting in line included, it's "slow".)
            let mut made = Made::Failed("slow".into());
            for _ in 0..200 {
                if ASKING.load(Ordering::Relaxed) != turn {
                    return;
                }
                let said = match net::fetch("GET", &url, net::Body::Empty).await {
                    Ok((200, bytes)) => serde_json::from_slice::<Said>(&bytes).ok(),
                    _ => None,
                };
                match said {
                    Some(s) if s.state == "making" => {
                        net::pause(1000).await;
                        continue;
                    }
                    Some(s) if s.state == "ready" => made = Made::Ready,
                    Some(s) => made = Made::Failed(s.why.unwrap_or_default()),
                    None => {}
                }
                break;
            }
            later(Box::new(move |app: &mut FileflopApp| {
                if app.as_pdf.as_ref().is_some_and(|(p, _)| *p == path) {
                    // (Where the browser shows PDFs in the page, all the pages take the picture's place.)
                    if made == Made::Ready && crate::media::shows_pdfs() {
                        let url = app.as_pdf_url(&path, false);
                        if let Some(v) = app.viewer.as_mut().filter(|v| v.entry.path == path) {
                            v.content = crate::media::show_pdf(&url);
                        }
                    }
                    app.as_pdf = Some((path, made));
                }
            }));
        });
    }

    /// The address of the PDF made of this file, when it is ready and the browser shows PDFs in the page.
    pub fn as_pdf_shown(&self, e: &Entry) -> Option<String> {
        let ready = self.as_pdf.as_ref().is_some_and(|(p, m)| *p == e.path && *m == Made::Ready);
        (ready && self.shows_as_pdf(e) && crate::media::shows_pdfs()).then(|| self.as_pdf_url(&e.path, false))
    }

    /// The band at the foot of the viewer for a file shown in full as a PDF; the room left above it.
    pub fn as_pdf_band(&mut self, ui: &mut Ui, e: &Entry, area: Rect) -> Rect {
        if !self.shows_as_pdf(e) {
            return area;
        }
        let Some(made) = self.as_pdf.as_ref().filter(|(p, _)| *p == e.path).map(|(_, m)| m.clone()) else { return area };
        let pal = self.pal;
        let band = Rect::from_min_max(egui::pos2(area.min.x, area.max.y - BAND), area.max);
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(band.shrink2(egui::vec2(4.0, 6.0))).layout(egui::Layout::right_to_left(egui::Align::Center)));
        let mut open = false;
        match &made {
            Made::Ready => open = primary_button(&mut child, if crate::media::shows_pdfs() { t("Open in a new tab") } else { t("Open all pages") }, Some(Icon::Open), None).on_hover_text(t("Opens the PDF in a new tab")).clicked(),
            Made::Asking | Made::Failed(_) => {}
        }
        child.add_space(10.0);
        let line = match &made {
            Made::Ready => t("Shown as a PDF made from the original. To change it, download the original."),
            Made::Asking => t("Making a PDF of all the pages…"),
            Made::Failed(why) if why == "big" => t("This file is too big to show all its pages. Download it to see them."),
            Made::Failed(why) if why == "slow" => t("Making a PDF of it took too long. Download it to see all the pages."),
            Made::Failed(_) => t("All its pages can't be shown here. Download it to see them."),
        };
        let asking = made == Made::Asking;
        child.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
            // (The spinner beside the words it belongs to.)
            if asking {
                ui.add(egui::Spinner::new().size(16.0).color(pal.accent));
                ui.add_space(6.0);
            }
            ui.add(egui::Label::new(RichText::new(line).font(font(12.5)).color(pal.subtle)).wrap());
        });
        if open {
            net::open_tab(&self.as_pdf_url(&e.path, false));
        }
        Rect::from_min_max(area.min, egui::pos2(area.max.x, band.min.y - 4.0))
    }
}

/// (Kept with the app: the file and where its PDF is.)
pub type AsPdf = Option<(PathBuf, Made)>;
