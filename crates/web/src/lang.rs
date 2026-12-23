//! The page in English, Nederlands, Deutsch, Français and Español (plan 043): the words, the tables they come
//! from, which language is shown, and the test that keeps the tables whole.
//!
//! How to wrap and translate a file:
//! 1. `use crate::lang::{t, tf, tn};` A text on screen becomes `t("Whole English sentence")`: a literal, at the
//!    place it is drawn. Never glue pieces: one sentence is one literal.
//! 2. With values in it: `tf("Shared with {name}", &[("name", &who)])`. Name the holes for what they hold.
//! 3. One and many: `tn(n, "1 file", "{n} files")` (`{n}` is the number); with other holes, `tnf`.
//! 4. A literal in a `const`, a `static` or a table (`Page`, `GROUPS`): `tl("…")` there, `look(x)` where it is shown.
//! 5. `t` only takes a literal (the test fails otherwise). A variable or closure called `t` hides the function:
//!    rename it. `format!` is for numbers and names, never to put words together.
//! 6. Add every new English text to your part of `crates/web/lang/` (`files.json`, `app.json`, …) as
//!    `"English": { "nl": "…", "de": "…", "fr": "…", "es": "…" }`, with the words of `lang/GLOSSARY.md`.
//! 7. `cargo test --offline -p fileflop-web --features picture lang::` says every text without a whole entry,
//!    an empty translation, and holes that differ from the English.
//! 8. Look at the screen in German (the longest) at 640x520: `FILEFLOP_SHOT_LANG=de`. Nothing cut off.
//! 9. What the server says (errors, its sentences) stays English for now: don't wrap those.
//! 10. Keys, ids, file names, variables, product names and what people typed are never wrapped.

use crate::app::FileflopApp;
use fileflop_shared::words::{self, Table, TRANSLATED};
use std::collections::BTreeMap;

pub use fileflop_shared::words::{look, t, tf, tl, tn, LANGS};
#[allow(unused_imports)]
pub use fileflop_shared::words::tnf;

/// The parts of the tables, in the order they are read: when two hold the same text, the first wins.
pub const PARTS: &[(&str, &str)] = &[
    ("ground.json", include_str!("../lang/ground.json")),
    ("files.json", include_str!("../lang/files.json")),
    ("app.json", include_str!("../lang/app.json")),
    ("pads.json", include_str!("../lang/pads.json")),
    ("panel-a.json", include_str!("../lang/panel-a.json")),
    ("panel-b.json", include_str!("../lang/panel-b.json")),
    ("panel-c.json", include_str!("../lang/panel-c.json")),
    ("shared.json", include_str!("../lang/shared.json")),
    ("plan-049.json", include_str!("../lang/plan-049.json")),
    ("plan-050.json", include_str!("../lang/plan-050.json")),
    ("plan-047.json", include_str!("../lang/plan-047.json")),
    ("plan-048.json", include_str!("../lang/plan-048.json")),
    ("plan-052.json", include_str!("../lang/plan-052.json")),
    ("plan-051.json", include_str!("../lang/plan-051.json")),
    ("plan-054.json", include_str!("../lang/plan-054.json")),
    ("plan-055.json", include_str!("../lang/plan-055.json")),
    ("plan-056.json", include_str!("../lang/plan-056.json")),
    ("plan-058.json", include_str!("../lang/plan-058.json")),
    ("performance.json", include_str!("../lang/performance.json")),
    ("plan-061.json", include_str!("../lang/plan-061.json")),
];

/// One part read: every English text with its translations by language code.
pub fn read_part(text: &str) -> Result<BTreeMap<String, BTreeMap<String, String>>, String> {
    serde_json::from_str(text).map_err(|e| e.to_string())
}

/// All the parts as one table (a part that can't be read is left out; the test says so).
pub fn table() -> Table {
    let mut out = Table::new();
    for (_, text) in PARTS {
        for (en, by) in read_part(text).unwrap_or_default() {
            out.entry(en).or_insert_with(|| TRANSLATED.map(|code| by.get(code).cloned().unwrap_or_default()));
        }
    }
    out
}

/// Puts the tables in place, once, at the start.
pub fn install() {
    words::install(table());
}

// ───────────────────────── which language is shown ─────────────────────────

impl FileflopApp {
    /// The languages people can choose here and the default one.
    pub fn languages(&self) -> (Vec<String>, String) {
        let looks = self.site_looks();
        words::settle(&looks.languages, &looks.language)
    }

    /// The language shown: the person's own while it is available, else this Fileflop's default. Before
    /// signing in: what was chosen on the sign-in screen in this browser, else the default.
    pub fn lang_shown(&self) -> String {
        let (available, default) = self.languages();
        let own = if self.user.is_some() { self.settings.lang.clone() } else { browser::kept() };
        words::shown(&own, &available, &default).to_string()
    }

    /// Every frame: the language shown follows the choices (no reload), and the page's `lang` with it. A choice
    /// made on the sign-in screen becomes the person's own when they sign in without one.
    pub fn follow_lang(&mut self, ctx: &eframe::egui::Context) {
        if self.user.is_some() {
            let kept = browser::kept();
            if !kept.is_empty() {
                browser::keep("");
                let (available, _) = self.languages();
                if self.settings.lang.is_empty() && available.contains(&kept) {
                    self.settings.lang = kept;
                    self.save_settings();
                }
            }
        }
        let shown = self.lang_shown();
        if words::set_lang(&shown) {
            browser::page_lang(&shown);
            ctx.request_repaint();
        }
    }

    /// The person chose a language (in My settings, their menu, or on the sign-in screen).
    pub fn choose_lang(&mut self, code: &str) {
        if self.user.is_some() {
            if self.settings.lang != code {
                self.settings.lang = code.to_string();
                self.save_settings();
            }
        } else {
            browser::keep(code);
        }
        if words::set_lang(&self.lang_shown()) {
            browser::page_lang(words::lang());
        }
        self.ctx.request_repaint();
    }
}

// ───────────────────────── the choosers ─────────────────────────

impl FileflopApp {
    /// The languages as rows of a menu (the person's menu at the top), each in its own language. Nothing
    /// when there is only one.
    pub fn lang_menu_rows(&mut self, ui: &mut eframe::egui::Ui) {
        let (available, _) = self.languages();
        if available.len() < 2 {
            return;
        }
        let shown = self.lang_shown();
        let pal = self.pal;
        crate::widgets::menu_line(ui, &pal);
        for code in &available {
            if crate::views::menu_check(ui, *code == shown, fileflop_shared::words::own_name(code), &pal) && *code != shown {
                self.choose_lang(code);
            }
        }
    }

    /// The languages as buttons side by side, wrapped (My settings).
    pub fn lang_buttons(&mut self, ui: &mut eframe::egui::Ui) {
        use eframe::egui::{self, Align2, CornerRadius, Sense, Stroke, StrokeKind};
        let (available, _) = self.languages();
        let shown = self.lang_shown();
        let pal = self.pal;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
            for code in &available {
                let name = fileflop_shared::words::own_name(code);
                let on = *code == shown;
                let w = crate::widgets::text_width(ui.painter(), name, crate::theme::font(13.5)) + 32.0;
                let (rect, resp) = ui.allocate_exact_size(egui::vec2(w.max(96.0), 36.0), Sense::click());
                let fill = if on { pal.accent_soft } else if resp.hovered() { pal.hover } else { pal.raised };
                ui.painter().rect(rect, CornerRadius::same(10), fill, Stroke::new(if on { 1.5 } else { 1.0 }, if on { pal.accent } else { pal.border }), StrokeKind::Inside);
                ui.painter().text(rect.center(), Align2::CENTER_CENTER, name, crate::theme::font(13.5), pal.text);
                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() && !on {
                    self.choose_lang(code);
                }
            }
        });
    }

    /// The small chooser at the top left of the sign-in screen: the globe and the language shown; a click
    /// opens the others. Nothing when there is only one.
    pub fn lang_corner(&mut self, ui: &mut eframe::egui::Ui, area: eframe::egui::Rect) {
        use eframe::egui::{self, Align2, CornerRadius, Pos2, Rect, Sense, Stroke, StrokeKind};
        let (available, _) = self.languages();
        if available.len() < 2 {
            return;
        }
        let pal = self.pal;
        let shown = self.lang_shown();
        let label = fileflop_shared::words::own_name(&shown);
        let w = crate::widgets::text_width(ui.painter(), label, crate::theme::font(13.0)) + 42.0;
        let r = Rect::from_min_size(Pos2::new(area.min.x + 16.0, area.min.y + 16.0), egui::vec2(w, 32.0));
        let resp = ui.interact(r, egui::Id::unique("signin-lang"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(t("Language"));
        ui.painter().rect(r, CornerRadius::same(9), if resp.hovered() { pal.hover } else { pal.card }, Stroke::new(1.0, if resp.hovered() { pal.accent } else { pal.border }), StrokeKind::Inside);
        crate::icons::draw(ui.painter(), Rect::from_center_size(Pos2::new(r.min.x + 19.0, r.center().y), egui::vec2(15.0, 15.0)), crate::icons::Icon::Globe, pal.subtle);
        ui.painter().text(Pos2::new(r.min.x + 32.0, r.center().y), Align2::LEFT_CENTER, label, crate::theme::font(13.0), pal.text);
        egui::Popup::menu(&resp).show(|ui| {
            ui.set_width(180.0);
            ui.spacing_mut().item_spacing.y = 1.0;
            for code in &available {
                if crate::views::menu_check(ui, *code == shown, fileflop_shared::words::own_name(code), &pal) && *code != shown {
                    self.choose_lang(code);
                }
            }
        });
    }
}

/// What the browser keeps: the language chosen before signing in, and the page's `lang` attribute.
#[cfg(target_arch = "wasm32")]
mod browser {
    use wasm_bindgen::{JsCast, JsValue};

    const KEY: &str = "fileflop-lang";

    fn storage() -> Option<JsValue> {
        let w = web_sys::window()?;
        js_sys::Reflect::get(&w, &JsValue::from_str("localStorage")).ok().filter(|s| !s.is_null() && !s.is_undefined())
    }

    fn call(name: &str, args: &[&str]) -> Option<JsValue> {
        let s = storage()?;
        let f = js_sys::Reflect::get(&s, &JsValue::from_str(name)).ok()?.dyn_into::<js_sys::Function>().ok()?;
        match args {
            [a] => f.call1(&s, &JsValue::from_str(a)).ok(),
            [a, b] => f.call2(&s, &JsValue::from_str(a), &JsValue::from_str(b)).ok(),
            _ => None,
        }
    }

    pub fn kept() -> String {
        call("getItem", &[KEY]).and_then(|v| v.as_string()).filter(|c| fileflop_shared::words::is_known(c)).unwrap_or_default()
    }

    pub fn keep(code: &str) {
        if code.is_empty() {
            call("removeItem", &[KEY]);
        } else {
            call("setItem", &[KEY, code]);
        }
    }

    pub fn page_lang(code: &str) {
        if let Some(root) = web_sys::window().and_then(|w| w.document()).and_then(|d| d.document_element()) {
            let _ = root.set_attribute("lang", code);
        }
    }
}

/// Outside the browser (pictures): kept in memory.
#[cfg(not(target_arch = "wasm32"))]
mod browser {
    use std::sync::Mutex;

    static KEPT: Mutex<String> = Mutex::new(String::new());

    pub fn kept() -> String {
        KEPT.lock().unwrap().clone()
    }
    pub fn keep(code: &str) {
        *KEPT.lock().unwrap() = code.to_string();
    }
    pub fn page_lang(_code: &str) {}
}

// ───────────────────────── keeping the tables whole ─────────────────────────

/// The texts handed to `t`, `tf`, `tn`, `tnf` and `tl` in Rust source, as the compiler reads them, with
/// the line each is on. A call whose text isn't a plain literal is an error: the tables could never hold it.
#[cfg(test)]
pub fn texts_in(src: &str) -> Result<Vec<(usize, String)>, String> {
    finder::find(src)
}

#[cfg(test)]
mod finder {
    /// The functions whose texts are looked up, and how many literal texts each takes after how many other
    /// arguments.
    const CALLS: &[(&str, usize, usize)] = &[("t", 0, 1), ("tf", 0, 1), ("tl", 0, 1), ("tn", 1, 2), ("tnf", 1, 2)];

    struct Lexer<'a> {
        s: &'a [char],
        i: usize,
        line: usize,
    }

    impl<'a> Lexer<'a> {
        fn peek(&self, k: usize) -> Option<char> {
            self.s.get(self.i + k).copied()
        }
        fn bump(&mut self) -> Option<char> {
            let c = self.s.get(self.i).copied()?;
            self.i += 1;
            if c == '\n' {
                self.line += 1;
            }
            Some(c)
        }
        fn skip_space_and_comments(&mut self) {
            loop {
                match (self.peek(0), self.peek(1)) {
                    (Some(c), _) if c.is_whitespace() => {
                        self.bump();
                    }
                    (Some('/'), Some('/')) => {
                        while self.peek(0).is_some_and(|c| c != '\n') {
                            self.bump();
                        }
                    }
                    (Some('/'), Some('*')) => self.block_comment(),
                    _ => return,
                }
            }
        }
        fn block_comment(&mut self) {
            self.bump();
            self.bump();
            let mut depth = 1;
            while depth > 0 {
                match (self.peek(0), self.peek(1)) {
                    (None, _) => return,
                    (Some('/'), Some('*')) => {
                        self.bump();
                        self.bump();
                        depth += 1;
                    }
                    (Some('*'), Some('/')) => {
                        self.bump();
                        self.bump();
                        depth -= 1;
                    }
                    _ => {
                        self.bump();
                    }
                }
            }
        }
        /// At a string literal (plain, raw, byte): its text. Else None, nothing taken.
        fn string(&mut self) -> Result<Option<String>, String> {
            let start = self.i;
            if self.peek(0) == Some('b') {
                self.bump();
            }
            if self.peek(0) == Some('r') && matches!(self.peek(1), Some('"') | Some('#')) {
                self.bump();
                let mut hashes = 0;
                while self.peek(0) == Some('#') {
                    self.bump();
                    hashes += 1;
                }
                if self.bump() != Some('"') {
                    self.i = start;
                    return Ok(None);
                }
                let mut out = String::new();
                loop {
                    match self.bump() {
                        None => return Err(format!("line {}: a raw string that doesn't end", self.line)),
                        Some('"') if (0..hashes).all(|k| self.peek(k) == Some('#')) => {
                            for _ in 0..hashes {
                                self.bump();
                            }
                            return Ok(Some(out));
                        }
                        Some(c) => out.push(c),
                    }
                }
            }
            if self.peek(0) != Some('"') {
                self.i = start;
                return Ok(None);
            }
            self.bump();
            let mut out = String::new();
            loop {
                match self.bump() {
                    None => return Err(format!("line {}: a string that doesn't end", self.line)),
                    Some('"') => return Ok(Some(out)),
                    Some('\\') => match self.bump() {
                        Some('n') => out.push('\n'),
                        Some('t') => out.push('\t'),
                        Some('r') => out.push('\r'),
                        Some('0') => out.push('\0'),
                        Some('\\') => out.push('\\'),
                        Some('"') => out.push('"'),
                        Some('\'') => out.push('\''),
                        Some('\n') => {
                            while self.peek(0).is_some_and(|c| c.is_whitespace()) {
                                self.bump();
                            }
                        }
                        Some('u') => {
                            let mut hex = String::new();
                            if self.bump() != Some('{') {
                                return Err(format!("line {}: a \\u without braces", self.line));
                            }
                            while let Some(c) = self.bump() {
                                if c == '}' {
                                    break;
                                }
                                hex.push(c);
                            }
                            let c = u32::from_str_radix(&hex.replace('_', ""), 16).ok().and_then(char::from_u32).ok_or_else(|| format!("line {}: \\u{{{hex}}} isn't a letter", self.line))?;
                            out.push(c);
                        }
                        Some('x') => {
                            let hex: String = [self.bump(), self.bump()].iter().flatten().collect();
                            out.push(u8::from_str_radix(&hex, 16).map_err(|_| format!("line {}: a wrong \\x", self.line))? as char);
                        }
                        other => return Err(format!("line {}: an escape the finder doesn't know: \\{}", self.line, other.unwrap_or(' '))),
                    },
                    Some(c) => out.push(c),
                }
            }
        }
        /// At `'`: a char literal is skipped, a lifetime too.
        fn quote(&mut self) {
            self.bump();
            if self.peek(0) == Some('\\') {
                self.bump();
                self.bump();
                while let Some(c) = self.bump() {
                    if c == '\'' {
                        break;
                    }
                }
            } else if self.peek(1) == Some('\'') {
                self.bump();
                self.bump();
            }
        }
        /// Skips one argument, up to the comma or the closing parenthesis at its own depth (not taken).
        fn skip_argument(&mut self) -> Result<(), String> {
            let mut depth = 0i32;
            loop {
                self.skip_space_and_comments();
                match self.peek(0) {
                    None => return Err(format!("line {}: a call that doesn't end", self.line)),
                    Some(',') | Some(')') if depth == 0 => return Ok(()),
                    Some('(') | Some('[') | Some('{') => {
                        depth += 1;
                        self.bump();
                    }
                    Some(')') | Some(']') | Some('}') => {
                        depth -= 1;
                        self.bump();
                    }
                    Some('"') => {
                        self.string()?;
                    }
                    Some('r') | Some('b') if self.string()?.is_some() => {}
                    Some('\'') => self.quote(),
                    _ => {
                        self.bump();
                    }
                }
            }
        }
    }

    pub fn find(src: &str) -> Result<Vec<(usize, String)>, String> {
        let chars: Vec<char> = src.chars().collect();
        let mut lx = Lexer { s: &chars, i: 0, line: 1 };
        let mut out = Vec::new();
        // The last word read and what came before it ("fn", ".", "::").
        let mut before = String::new();
        loop {
            lx.skip_space_and_comments();
            let Some(c) = lx.peek(0) else { break };
            if c == '"' || ((c == 'r' || c == 'b') && matches!(lx.peek(1), Some('"') | Some('#') | Some('r'))) {
                if lx.string()?.is_some() {
                    before.clear();
                    continue;
                }
            }
            if c == '\'' {
                lx.quote();
                before.clear();
                continue;
            }
            if c.is_alphanumeric() || c == '_' {
                let mut word = String::new();
                while lx.peek(0).is_some_and(|c| c.is_alphanumeric() || c == '_') {
                    word.push(lx.bump().unwrap());
                }
                // The tests at the end of a file call these with texts of their own.
                if word == "cfg" && before == "#[" {
                    let rest: String = chars[lx.i..].iter().take(60).collect();
                    let rest: String = rest.split_whitespace().collect::<Vec<_>>().join(" ");
                    if rest.starts_with("(test)] mod ") || rest.starts_with("(test)] pub(crate) mod ") || rest.starts_with("(test)] pub mod ") {
                        break;
                    }
                }
                let call = CALLS.iter().find(|(name, _, _)| *name == word);
                let after_dot = before == ".";
                let defined = before == "fn";
                before = word.clone();
                let Some((name, skip, texts)) = call else { continue };
                if after_dot || defined {
                    continue;
                }
                let line = lx.line;
                lx.skip_space_and_comments();
                if lx.peek(0) != Some('(') {
                    continue;
                }
                lx.bump();
                for _ in 0..*skip {
                    lx.skip_argument()?;
                    lx.bump();
                }
                for k in 0..*texts {
                    lx.skip_space_and_comments();
                    match lx.string()? {
                        Some(text) => out.push((line, text)),
                        None => return Err(format!("line {line}: {name}( takes a literal text (\"…\"), not a value")),
                    }
                    lx.skip_space_and_comments();
                    if k + 1 < *texts && lx.bump() != Some(',') {
                        return Err(format!("line {line}: {name}( takes {texts} literal texts"));
                    }
                }
                continue;
            }
            // Punctuation: "::" and "." and "#[" are remembered for the word after them.
            lx.bump();
            before = match (c, lx.peek(0)) {
                (':', Some(':')) => {
                    lx.bump();
                    "::".into()
                }
                ('#', Some('[')) => {
                    lx.bump();
                    "#[".into()
                }
                ('.', _) => ".".into(),
                _ => String::new(),
            };
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fileflop_shared::words::{holes, translate, LANGS};
    use std::path::{Path, PathBuf};

    fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                rust_files(&p, out);
            } else if p.extension().is_some_and(|x| x == "rs") {
                out.push(p);
            }
        }
    }

    /// Every text of the page's source and of what it shares with the server, with where it is.
    fn every_text() -> Vec<(String, String)> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut files = Vec::new();
        rust_files(&root.join("src"), &mut files);
        rust_files(&root.join("../shared/src"), &mut files);
        files.sort();
        let mut out = Vec::new();
        let mut wrong = Vec::new();
        for f in files {
            let src = std::fs::read_to_string(&f).unwrap();
            match texts_in(&src) {
                Ok(found) => out.extend(found.into_iter().map(|(line, text)| (format!("{}:{line}", f.strip_prefix(root).unwrap_or(&f).display()), text))),
                Err(e) => wrong.push(format!("{}: {e}", f.display())),
            }
        }
        assert!(wrong.is_empty(), "texts the finder can't read:\n{}", wrong.join("\n"));
        out
    }

    #[test]
    fn the_finder_reads_texts_as_the_compiler_does() {
        let src = r##"
            let a = t("Sign out");
            let b = crate::lang::t( "Two\nlines \"quoted\" \u{e9}" );
            let c = tf("Shared with {name}", &[("name", &who)]);
            let d = tn(files.len(), "1 file", "{n} files");
            let e = tnf(count(a, (b, c)), "1 file in {place}", "{n} files in {place}", &[("place", &p)]);
            const F: &str = tl("For members");
            let g = t(r#"Raw "one""#);
            let h = t("A long \
                       line");
            // t("in a comment") /* t("in a block") */
            let i = "t(\"in a string\")";
            let j = x.t("a method"); fn t(en: &str) {} use words::{t, tf};
            let k = 'x'; let q = '"'; let e = '\''; let l: &'static str = t("after a lifetime");
        "##;
        let got: Vec<String> = texts_in(src).unwrap().into_iter().map(|(_, t)| t).collect();
        assert_eq!(got, ["Sign out", "Two\nlines \"quoted\" é", "Shared with {name}", "1 file", "{n} files", "1 file in {place}", "{n} files in {place}", "For members", "Raw \"one\"", "A long line", "after a lifetime"]);
        // A value instead of a literal can never be in the tables.
        assert!(texts_in("let x = t(name);").unwrap_err().contains("literal"));
        assert!(texts_in("let x = tn(n, one, \"{n} files\");").unwrap_err().contains("literal"));
        assert!(texts_in("let x = tf(&format!(\"{a}\"), &[]);").unwrap_err().contains("literal"));
        // The tests at the end of a file are left out.
        assert!(texts_in("t(\"x\");\n#[cfg(test)]\nmod tests { fn a() { t(made_up); } }").unwrap().len() == 1);
    }

    #[test]
    fn every_part_of_the_tables_is_read_and_whole() {
        let mut wrong = Vec::new();
        for (name, text) in PARTS {
            match read_part(text) {
                Err(e) => wrong.push(format!("{name}: {e}")),
                Ok(part) => {
                    for (en, by) in part {
                        for code in TRANSLATED {
                            match by.get(code).map(|s| s.trim()) {
                                None | Some("") => wrong.push(format!("{name}: \"{en}\" has no {code}")),
                                Some(tr) if holes(tr) != holes(&en) => wrong.push(format!("{name}: \"{en}\" in {code} has the holes {:?}, not {:?}", holes(tr), holes(&en))),
                                _ => {}
                            }
                        }
                        if let Some(odd) = by.keys().find(|k| !TRANSLATED.contains(&k.as_str())) {
                            wrong.push(format!("{name}: \"{en}\" has a language Fileflop doesn't: {odd}"));
                        }
                    }
                }
            }
        }
        assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
    }

    /// Every text the page hands to `t`, `tf`, `tn`, `tnf` or `tl` has all four translations.
    #[test]
    fn every_text_on_the_page_is_translated() {
        let table = table();
        let texts = every_text();
        let mut missing: Vec<String> = Vec::new();
        for (at, en) in &texts {
            for (i, (code, _)) in LANGS.iter().enumerate().skip(1) {
                if translate(&table, i, en).is_none() {
                    missing.push(format!("{at}: \"{en}\" has no {code}"));
                    break;
                }
            }
        }
        missing.sort();
        missing.dedup();
        assert!(missing.is_empty(), "{} texts without a whole entry (add them to a part in crates/web/lang/):\n{}", missing.len(), missing.join("\n"));
        // (So an empty finder can't pass: the screens of plan 043 alone have this many.)
        let distinct: std::collections::BTreeSet<&String> = texts.iter().map(|(_, t)| t).collect();
        assert!(distinct.len() >= 250, "only {} texts found", distinct.len());
    }

    /// The page's fonts hold every letter the four languages need (each font alone: egui's own behind them
    /// would hide a gap).
    #[test]
    fn the_fonts_hold_every_letter_of_the_languages() {
        let needed = "éèêëïîôöüûäàâáíóúñçœæßÉÈÊÀÂÇÄÖÜÑÁÍÓÚÎÔŒ¿¡«»„“”’‘…–—";
        let mut table_letters: std::collections::BTreeSet<char> = needed.chars().collect();
        for (_, words) in table() {
            for w in words {
                table_letters.extend(w.chars().filter(|c| !c.is_ascii()));
            }
        }
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/fonts");
        let mut gaps = Vec::new();
        for (file, also_letters) in [("Manrope-Variable.ttf", true), ("Sora-SemiBold.ttf", true), ("JetBrainsMono-Regular.ttf", false)] {
            let data = std::fs::read(root.join(file)).unwrap();
            let face = ttf_parser::Face::parse(&data, 0).unwrap();
            let check: Vec<char> = if also_letters { table_letters.iter().copied().collect() } else { needed.chars().collect() };
            let missing: String = check.into_iter().filter(|c| face.glyph_index(*c).is_none()).collect();
            if !missing.is_empty() {
                gaps.push(format!("{file} lacks {missing}"));
            }
        }
        assert!(gaps.is_empty(), "{}", gaps.join("\n"));
    }
}
