//! A picture pasted, or a file dropped, into an open pad: kept in the person's own files, in the folder
//! "Scratchpad" of "My files" (made when needed; a name that is taken gets a number), through the usual
//! upload (`/api/upload` with `into=scratchpad`: the upload right, the space left, the size limits, all
//! checked by the server). Then the file's place goes into the pad's text at the cursor, as an edit like
//! any other, in plain words: in a pad shared with others it means something only to the person who put it
//! there, and gives nobody else a way to it. Pasting is caught in `static/start.js`.

use crate::app::{FileflopApp, Place};
use crate::lang::{t, tf};
use crate::net::{self, Body};
use fileflop_shared::api::{OpResult, RootKind};
use fileflop_shared::pad::PAD_FOLDER;
use std::cell::{Cell, RefCell};

thread_local! {
    /// The files on their way to the server (kept while they go), by a number of their own.
    static SENDING: RefCell<Vec<(u64, net::Sending)>> = const { RefCell::new(Vec::new()) };
    static NEXT: Cell<u64> = const { Cell::new(0) };
    /// What the page last told start.js about taking pasted files.
    static TAKES: Cell<bool> = const { Cell::new(false) };
}

#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
/// The name a pasted file is kept under: a picture is "Pasted picture.png" (the browser calls every one
/// "image.png"); anything else keeps its own name.
pub fn pasted_name(name: &str, kind: &str) -> String {
    let ext = match kind {
        "image/png" => Some("png"),
        "image/jpeg" => Some("jpg"),
        "image/gif" => Some("gif"),
        "image/webp" => Some("webp"),
        "image/svg+xml" => Some("svg"),
        "image/bmp" => Some("bmp"),
        _ => None,
    };
    match ext {
        Some(ext) => format!("Pasted picture.{ext}"),
        None if crate::app::valid_name(name).is_ok() => name.trim().to_string(),
        None => "Pasted file".to_string(),
    }
}

impl FileflopApp {
    /// Whether files pasted go into the open pad now.
    fn pad_takes_files(&self) -> bool {
        self.user.is_some() && self.place == Place::Pads && self.pads.open.is_some() && self.dialog.is_none()
    }

    /// Every frame: tells start.js whether a paste of files is the page's.
    pub fn pad_paste_switch(&self) {
        let on = self.pad_takes_files();
        if TAKES.with(|cell| cell.replace(on)) != on {
            net::takes_paste(on);
        }
    }

    /// Listens for files pasted into the page (start.js hands them over).
    #[cfg(target_arch = "wasm32")]
    pub fn hear_pastes(&self) {
        let later = self.later();
        net::on_paste(move |files| {
            later(Box::new(move |app: &mut FileflopApp| {
                if !app.pad_takes_files() {
                    return;
                }
                let named = files.into_iter().map(|(name, kind, body)| (pasted_name(&name, &kind), body)).collect();
                app.pad_put_files(named);
            }));
        });
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn hear_pastes(&self) {}

    /// Files pasted or dropped onto the Scratchpad: kept in "My files", their places put in the open pad.
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    pub fn pad_put_files(&mut self, files: Vec<(String, Body)>) {
        if files.is_empty() {
            return;
        }
        let Some(pad) = self.pads.open.as_ref() else {
            return self.oops(t("Open a pad first."));
        };
        let (pad_id, info, looking) = (pad.client.pad.clone(), pad.info.clone(), pad.looking_back());
        if info.read_only {
            return self.oops(t("You can only read this pad."));
        }
        if looking {
            return self.oops(t("An earlier version is shown. Close it first."));
        }
        if !self.may().upload {
            return self.oops(t("You may not upload files. Ask an admin."));
        }
        let Some(home) = self.roots.iter().find(|r| r.kind == RootKind::Home) else {
            return self.oops(t("You have no \"My files\" to keep it in. Ask an admin."));
        };
        let (root, home_name) = (home.id.clone(), home.name.clone());
        let shared = !info.from.is_empty() || !info.shared_with.is_empty();
        for (name, body) in files {
            let url = net::url("/api/upload", &[("root", &root), ("dir", "/"), ("into", "scratchpad"), ("name", &name)]);
            let n = NEXT.with(|c| {
                c.set(c.get() + 1);
                c.get()
            });
            let later = self.later();
            let (pad_id, home_name) = (pad_id.clone(), home_name.clone());
            self.busy += 1;
            let sent = net::send_with_progress(&url, body, |_| {}, move |answer| {
                later(Box::new(move |app: &mut FileflopApp| {
                    SENDING.with(|s| s.borrow_mut().retain(|(m, _)| *m != n));
                    app.busy = app.busy.saturating_sub(1);
                    app.pad_file_kept(answer, &pad_id, &home_name, shared);
                }));
            });
            match sent {
                Ok(s) => SENDING.with(|v| v.borrow_mut().push((n, s))),
                Err(e) => {
                    self.busy = self.busy.saturating_sub(1);
                    self.oops(e);
                }
            }
        }
    }

    fn pad_file_kept(&mut self, answer: Result<(u16, Vec<u8>), String>, pad: &str, home_name: &str, shared: bool) {
        let (signed_out, result) = crate::app::answer_of(answer);
        if signed_out && self.user.is_some() {
            self.signed_out();
            self.sign_in.error = Some(t("You were signed out. Please sign in again.").into());
            return;
        }
        let path = match result.and_then(|bytes| serde_json::from_slice::<OpResult>(&bytes).map_err(|_| t("The server's answer couldn't be read.").to_string())) {
            Ok(done) => done.select.first().map(|p| p.to_string_lossy().to_string()).unwrap_or_default(),
            Err(e) => return self.oops(tf("Nothing was put into the pad: {reason}", &[("reason", &e)])),
        };
        // "My files/Scratchpad/Pasted picture.png": plain words, no link.
        let line = format!("{home_name}{path}");
        let place = format!("{home_name}/{PAD_FOLDER}");
        if !self.pad_insert_line(pad, &line) {
            self.toast(tf("Kept in {place}. The pad was closed, so nothing was put in.", &[("place", &place)]));
        } else if shared {
            self.toast(tf("Kept in {place}. Only you can open it.", &[("place", &place)]));
        } else {
            self.toast(tf("Kept in {place}.", &[("place", &place)]));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::pasted_name;

    #[test]
    fn pasted_files_get_plain_names() {
        assert_eq!(pasted_name("image.png", "image/png"), "Pasted picture.png");
        assert_eq!(pasted_name("image.jpeg", "image/jpeg"), "Pasted picture.jpg");
        assert_eq!(pasted_name("notes.txt", "text/plain"), "notes.txt");
        assert_eq!(pasted_name("a/b", ""), "Pasted file");
        assert_eq!(pasted_name("", ""), "Pasted file");
    }
}
