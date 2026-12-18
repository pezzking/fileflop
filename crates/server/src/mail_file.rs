//! Mail files (`.eml`) read for the viewer (plan 056): the head (From, To, Cc, Date, Subject, with RFC 2047
//! words decoded), the text (the plain part; else the HTML part with its tags taken out: HTML is never handed
//! to the page as HTML, and nothing it names is fetched), and the attachments, which can be downloaded or saved
//! beside the mail. Quoted-printable and base64, and the common charsets (UTF-8, ISO-8859-1 and -15,
//! windows-1252). Everything in a mail is untrusted: at most `MOST_BYTES` read, parts and nesting counted, names
//! of attachments cleaned and never used as paths as they are.

use crate::accounts::User;
use crate::api::{self, bad, need, reply};
use crate::http::{problem, read_json, respond, Answer, App};
use fileflop_shared::mailfile::{MailAttachment, MailAttachmentSave, MailShown};
use std::io::Read;
use tiny_http::Request;

/// Bytes of a mail file read, at most.
pub const MOST_BYTES: u64 = 50_000_000;
/// Parts of a mail looked at, at most.
const MOST_PARTS: usize = 500;
/// Multiparts inside multiparts, at most.
const MOST_NESTING: usize = 20;
/// Characters of text handed to the page, at most.
const MOST_TEXT: usize = 300_000;
/// Bytes of the head of a part, at most.
const MOST_HEAD: usize = 256 * 1024;

/// One part of a mail: its head (names in lower case, values unfolded) and its body as it is in the file.
struct Part<'a> {
    head: Vec<(String, String)>,
    body: &'a [u8],
}

impl Part<'_> {
    fn get(&self, name: &str) -> Option<&str> {
        self.head.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
    }
}

/// Splits a head from its body at the first empty line.
fn split(bytes: &[u8]) -> Part<'_> {
    let mut at = 0;
    let mut end_head = bytes.len();
    let mut body_from = bytes.len();
    while at < bytes.len() {
        let line_end = bytes[at..].iter().position(|&b| b == b'\n').map(|i| at + i).unwrap_or(bytes.len());
        let line = &bytes[at..line_end];
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        if line.is_empty() {
            end_head = at;
            body_from = (line_end + 1).min(bytes.len());
            break;
        }
        at = line_end + 1;
        if at > MOST_HEAD {
            end_head = at.min(bytes.len());
            body_from = end_head;
            break;
        }
    }
    let head_text = latin1_or_utf8(&bytes[..end_head.min(bytes.len())]);
    let mut head: Vec<(String, String)> = Vec::new();
    for line in head_text.lines() {
        if line.starts_with([' ', '\t']) {
            if let Some((_, v)) = head.last_mut() {
                v.push(' ');
                v.push_str(line.trim());
            }
            continue;
        }
        if let Some((n, v)) = line.split_once(':') {
            if head.len() < 1000 {
                head.push((n.trim().to_ascii_lowercase(), v.trim().to_string()));
            }
        }
    }
    Part { head, body: &bytes[body_from.min(bytes.len())..] }
}

/// Text that should be ASCII (a head): UTF-8 when it is, else each byte as a letter of Latin-1.
fn latin1_or_utf8(b: &[u8]) -> String {
    match std::str::from_utf8(b) {
        Ok(s) => s.to_string(),
        Err(_) => b.iter().map(|&c| c as char).collect(),
    }
}

/// Bytes in a charset as text: UTF-8 (and ASCII), ISO-8859-1, ISO-8859-15 and windows-1252; anything else is
/// read as UTF-8 where it can be.
pub fn decode_charset(bytes: &[u8], charset: &str) -> String {
    let cs = charset.trim().trim_matches('"').to_ascii_lowercase();
    match cs.as_str() {
        "iso-8859-1" | "latin1" | "latin-1" | "iso8859-1" | "l1" => bytes.iter().map(|&c| c as char).collect(),
        "iso-8859-15" | "latin9" | "latin-9" | "iso8859-15" => bytes
            .iter()
            .map(|&c| match c {
                0xA4 => '€',
                0xA6 => 'Š',
                0xA8 => 'š',
                0xB4 => 'Ž',
                0xB8 => 'ž',
                0xBC => 'Œ',
                0xBD => 'œ',
                0xBE => 'Ÿ',
                c => c as char,
            })
            .collect(),
        "windows-1252" | "cp1252" | "x-cp1252" => bytes.iter().map(|&c| cp1252(c)).collect(),
        _ => String::from_utf8_lossy(bytes).into_owned(),
    }
}

fn cp1252(c: u8) -> char {
    const HIGH: [char; 32] = [
        '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž', '\u{8f}', '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9d}', 'ž', 'Ÿ',
    ];
    if (0x80..0xA0).contains(&c) {
        HIGH[(c - 0x80) as usize]
    } else {
        c as char
    }
}

fn base64_bytes(text: &[u8]) -> Vec<u8> {
    use base64::Engine;
    let clean: Vec<u8> = text.iter().copied().filter(|c| c.is_ascii_alphanumeric() || matches!(c, b'+' | b'/')).collect();
    base64::engine::general_purpose::STANDARD_NO_PAD.decode(&clean).unwrap_or_else(|_| {
        // (A length that can't be whole: the last letters are dropped.)
        let keep = clean.len() - clean.len() % 4;
        base64::engine::general_purpose::STANDARD_NO_PAD.decode(&clean[..keep]).unwrap_or_default()
    })
}

/// Quoted-printable: `=XX` a byte, `=` at a line's end joins it with the next. (`underscore`: `_` is a space,
/// as in an encoded word.)
fn quoted_printable(text: &[u8], underscore: bool) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len());
    let mut i = 0;
    let hex = |b: u8| (b as char).to_digit(16).map(|d| d as u8);
    while i < text.len() {
        let c = text[i];
        if c == b'=' {
            if text.get(i + 1) == Some(&b'\r') && text.get(i + 2) == Some(&b'\n') {
                i += 3;
                continue;
            }
            if text.get(i + 1) == Some(&b'\n') {
                i += 2;
                continue;
            }
            if let (Some(a), Some(b)) = (text.get(i + 1).and_then(|&x| hex(x)), text.get(i + 2).and_then(|&x| hex(x))) {
                out.push(a * 16 + b);
                i += 3;
                continue;
            }
            out.push(c);
        } else if c == b'_' && underscore {
            out.push(b' ');
        } else {
            out.push(c);
        }
        i += 1;
    }
    out
}

/// A head's value with its encoded words (`=?utf-8?B?...?=`, `=?iso-8859-1?Q?...?=`) decoded; the space
/// between two encoded words is dropped, as RFC 2047 says.
pub fn decode_words(value: &str) -> String {
    let mut out = String::new();
    let mut rest = value;
    let mut last_was_word = false;
    while let Some(start) = rest.find("=?") {
        let before = &rest[..start];
        let after = &rest[start + 2..];
        // charset ? encoding ? text ?=
        let parsed = (|| {
            let (charset, after) = after.split_once('?')?;
            let (enc, after) = after.split_once('?')?;
            let end = after.find("?=")?;
            let text = &after[..end];
            let bytes = match enc.to_ascii_lowercase().as_str() {
                "b" => base64_bytes(text.as_bytes()),
                "q" => quoted_printable(text.as_bytes(), true),
                _ => return None,
            };
            // (A language after a star: `utf-8*en`.)
            let charset = charset.split('*').next().unwrap_or("");
            Some((decode_charset(&bytes, charset), &after[end + 2..]))
        })();
        match parsed {
            Some((word, next)) => {
                if !(last_was_word && before.trim().is_empty()) {
                    out.push_str(before);
                }
                out.push_str(&word);
                rest = next;
                last_was_word = true;
            }
            None => {
                out.push_str(&rest[..start + 2]);
                rest = &rest[start + 2..];
                last_was_word = false;
            }
        }
    }
    out.push_str(rest);
    // (No line ends or other control letters in a head that is shown on one line.)
    out.chars().map(|c| if c.is_control() { ' ' } else { c }).collect()
}

/// A content type and its parameters: (`text/plain`, [(`charset`, `utf-8`)]), names in lower case.
fn content_type(value: &str) -> (String, Vec<(String, String)>) {
    let mut parts = split_params(value);
    let kind = if parts.is_empty() { String::new() } else { parts.remove(0).trim().to_ascii_lowercase() };
    let mut params: Vec<(String, String)> = Vec::new();
    for p in parts {
        if let Some((n, v)) = p.split_once('=') {
            let v = v.trim();
            let v = v.strip_prefix('"').and_then(|x| x.strip_suffix('"')).unwrap_or(v);
            params.push((n.trim().to_ascii_lowercase(), v.replace("\\\"", "\"")));
        }
    }
    (kind, params)
}

/// `a; b="x;y"; c` into its pieces, quotes kept whole.
fn split_params(value: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    for c in value.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                cur.push(c);
            }
            ';' if !quoted => out.push(std::mem::take(&mut cur)),
            _ => cur.push(c),
        }
    }
    out.push(cur);
    out
}

/// A parameter, also as RFC 2231 writes it (`name*=utf-8''a%20b`, `name*0=`, `name*1=`).
fn param(params: &[(String, String)], name: &str) -> Option<String> {
    if let Some((_, v)) = params.iter().find(|(n, _)| n == name) {
        return Some(decode_words(v));
    }
    if let Some((_, v)) = params.iter().find(|(n, _)| *n == format!("{name}*")) {
        return Some(rfc2231(v));
    }
    // Pieces: name*0, name*1 (or name*0*, …), in order.
    let mut joined = String::new();
    let mut extended = false;
    for i in 0..50 {
        if let Some((_, v)) = params.iter().find(|(n, _)| *n == format!("{name}*{i}")) {
            joined.push_str(v);
        } else if let Some((_, v)) = params.iter().find(|(n, _)| *n == format!("{name}*{i}*")) {
            joined.push_str(v);
            extended = true;
        } else {
            break;
        }
    }
    if joined.is_empty() {
        None
    } else if extended {
        Some(rfc2231(&joined))
    } else {
        Some(joined)
    }
}

fn rfc2231(v: &str) -> String {
    let mut it = v.splitn(3, '\'');
    let (charset, _lang, text) = match (it.next(), it.next(), it.next()) {
        (Some(c), Some(l), Some(t)) => (c, l, t),
        _ => ("utf-8", "", v),
    };
    let mut bytes = Vec::new();
    let b = text.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(x) = u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or("zz"), 16) {
                bytes.push(x);
                i += 3;
                continue;
            }
        }
        bytes.push(b[i]);
        i += 1;
    }
    decode_charset(&bytes, charset)
}

/// A part's body as its bytes, its transfer encoding undone.
fn decoded(part: &Part) -> Vec<u8> {
    match part.get("content-transfer-encoding").map(|s| s.trim().to_ascii_lowercase()).as_deref() {
        Some("base64") => base64_bytes(part.body),
        Some("quoted-printable") => quoted_printable(part.body, false),
        _ => part.body.to_vec(),
    }
}

/// The parts of a multipart body, between its boundary lines.
fn subparts<'a>(body: &'a [u8], boundary: &str) -> Vec<&'a [u8]> {
    let mark = format!("--{boundary}");
    let mark = mark.as_bytes();
    let mut out = Vec::new();
    let mut start: Option<usize> = None;
    let mut at = 0;
    while at <= body.len() {
        let line_end = body[at..].iter().position(|&b| b == b'\n').map(|i| at + i).unwrap_or(body.len());
        let line = &body[at..line_end];
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        if line.starts_with(mark) {
            let rest = &line[mark.len()..];
            if let Some(s) = start {
                // (The line end before a boundary belongs to it.)
                let mut end = at;
                if end > s && body[end - 1] == b'\n' {
                    end -= 1;
                    if end > s && body[end - 1] == b'\r' {
                        end -= 1;
                    }
                }
                out.push(&body[s..end.max(s)]);
                if out.len() >= MOST_PARTS {
                    return out;
                }
            }
            if rest.starts_with(b"--") {
                return out;
            }
            start = Some((line_end + 1).min(body.len()));
        }
        if line_end >= body.len() {
            break;
        }
        at = line_end + 1;
    }
    // (No closing boundary: the last part goes to the end.)
    if let Some(s) = start {
        if s < body.len() {
            out.push(&body[s..]);
        }
    }
    out
}

/// What the walk through a mail found.
#[derive(Default)]
struct Found {
    plain: Option<String>,
    html: Option<String>,
    attachments: Vec<(MailAttachment, Vec<u8>)>,
    parts: usize,
    /// Only the attachment of this place is kept whole (the others: their size only).
    keep: Option<usize>,
}

fn walk(bytes: &[u8], depth: usize, found: &mut Found) {
    found.parts += 1;
    if found.parts > MOST_PARTS || depth > MOST_NESTING {
        return;
    }
    let part = split(bytes);
    let (kind, params) = content_type(part.get("content-type").unwrap_or("text/plain"));
    let kind = if kind.is_empty() { "text/plain".to_string() } else { kind };
    if kind.starts_with("multipart/") {
        if let Some(boundary) = param(&params, "boundary").filter(|b| !b.is_empty() && b.len() <= 200) {
            for sub in subparts(part.body, &boundary) {
                walk(sub, depth + 1, found);
            }
            return;
        }
    }
    let (disposition, dparams) = content_type(part.get("content-disposition").unwrap_or(""));
    let name = param(&dparams, "filename").or_else(|| param(&params, "name"));
    let attached = disposition == "attachment" || name.is_some() || !(kind.starts_with("text/") || kind.starts_with("multipart/"));
    if !attached && kind == "text/plain" && found.plain.is_none() {
        found.plain = Some(decode_charset(&decoded(&part), &param(&params, "charset").unwrap_or_default()));
        return;
    }
    if !attached && kind == "text/html" && found.html.is_none() {
        found.html = Some(decode_charset(&decoded(&part), &param(&params, "charset").unwrap_or_default()));
        return;
    }
    if !attached {
        return;
    }
    let index = found.attachments.len();
    let data = decoded(&part);
    let fallback = if kind == "message/rfc822" { "message.eml" } else { "attachment" };
    let name = safe_name(name.as_deref().unwrap_or(""), fallback);
    let size = data.len() as u64;
    let data = if found.keep == Some(index) { data } else { Vec::new() };
    found.attachments.push((MailAttachment { index, name, size, kind: kind.chars().take(100).collect() }, data));
}

/// A name of an attachment that is safe to save under: its last part only, no control letters, no `:` or `\`,
/// not hidden, not one of Fileflop's own; `fallback` when nothing is left.
pub fn safe_name(name: &str, fallback: &str) -> String {
    let name: String = name.chars().map(|c| if c.is_control() || c == '\\' || c == ':' { '_' } else { c }).collect();
    let name = crate::remote::clean_name(&name).unwrap_or_default();
    let name = name.trim().trim_start_matches('.').trim().to_string();
    let name: String = name.chars().take(200).collect();
    if name.is_empty() || crate::ops::valid_name(&name).is_err() {
        fallback.to_string()
    } else {
        name
    }
}

/// The text of HTML, never HTML: tags taken out (with what is inside `script`, `style` and `head`), line
/// breaks where blocks end, the common entities decoded, empty lines gathered.
pub fn html_to_text(html: &str) -> String {
    let mut out = String::with_capacity(html.len() / 2);
    let lower = html.to_ascii_lowercase();
    let mut i = 0;
    let b = html.as_bytes();
    while i < b.len() {
        if b[i] == b'<' {
            let end = match html[i..].find('>') {
                Some(e) => i + e + 1,
                None => break,
            };
            let tag = &lower[i + 1..end - 1];
            let name: String = tag.trim_start_matches('/').chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
            if !tag.starts_with('/') && matches!(name.as_str(), "script" | "style" | "head" | "title") {
                // (What is inside is left out, up to its closing tag.)
                let close = format!("</{name}");
                i = lower[end..].find(&close).map(|p| end + p).and_then(|p| lower[p..].find('>').map(|q| p + q + 1)).unwrap_or(b.len());
                continue;
            }
            if tag.starts_with("!--") {
                i = lower[i..].find("-->").map(|p| i + p + 3).unwrap_or(b.len());
                continue;
            }
            match name.as_str() {
                "br" | "p" | "div" | "tr" | "li" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "table" | "ul" | "ol" | "blockquote" | "hr" => out.push('\n'),
                "td" | "th" => out.push('\t'),
                _ => {}
            }
            if name == "li" && !tag.starts_with('/') {
                out.push_str("• ");
            }
            i = end;
            continue;
        }
        if b[i] == b'&' {
            if let Some(semi) = html[i..].find(';').filter(|&s| s <= 10) {
                let ent = &html[i + 1..i + semi];
                let ch = match ent {
                    "amp" => Some('&'),
                    "lt" => Some('<'),
                    "gt" => Some('>'),
                    "quot" => Some('"'),
                    "apos" => Some('\''),
                    "nbsp" => Some(' '),
                    _ if ent.starts_with("#x") || ent.starts_with("#X") => u32::from_str_radix(&ent[2..], 16).ok().and_then(char::from_u32),
                    _ if ent.starts_with('#') => ent[1..].parse::<u32>().ok().and_then(char::from_u32),
                    _ => None,
                };
                if let Some(c) = ch {
                    out.push(c);
                    i += semi + 1;
                    continue;
                }
            }
        }
        // (One whole letter at a time.)
        let len = html[i..].chars().next().map(char::len_utf8).unwrap_or(1);
        let piece = &html[i..i + len];
        if piece == "\r" {
        } else if piece == "\n" || piece == "\t" {
            out.push(' ');
        } else {
            out.push_str(piece);
        }
        i += len;
    }
    // Spaces at the ends of lines, and more than one empty line, go.
    let mut tidy = String::with_capacity(out.len());
    let mut blank = 0;
    for line in out.lines() {
        let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
        if line.is_empty() {
            blank += 1;
            if blank > 1 || tidy.is_empty() {
                continue;
            }
        } else {
            blank = 0;
        }
        tidy.push_str(&line);
        tidy.push('\n');
    }
    tidy.trim_end().to_string()
}

/// Reads a mail. `keep`: the attachment whose bytes are wanted.
fn read_mail(bytes: &[u8], file_cut: bool, keep: Option<usize>) -> (MailShown, Vec<(MailAttachment, Vec<u8>)>) {
    let top = split(bytes);
    let head = |n: &str| top.get(n).map(decode_words).unwrap_or_default();
    let mut found = Found { keep, ..Default::default() };
    walk(bytes, 0, &mut found);
    let (mut body, from_html) = match (found.plain.take(), found.html.take()) {
        (Some(p), _) if !p.trim().is_empty() => (p, false),
        (_, Some(h)) => (html_to_text(&h), true),
        (Some(p), None) => (p, false),
        (None, None) => (String::new(), false),
    };
    let mut cut = file_cut;
    if body.len() > MOST_TEXT {
        let mut end = MOST_TEXT;
        while !body.is_char_boundary(end) {
            end -= 1;
        }
        body.truncate(end);
        cut = true;
    }
    let body = body.replace("\r\n", "\n");
    let shown = MailShown {
        from: head("from"),
        to: head("to"),
        cc: head("cc"),
        date: head("date"),
        subject: head("subject"),
        body,
        from_html,
        cut,
        attachments: found.attachments.iter().map(|(a, _)| a.clone()).collect(),
    };
    (shown, found.attachments)
}

/// Reads a mail from its bytes, for the viewer.
pub fn shown(bytes: &[u8], file_cut: bool) -> MailShown {
    read_mail(bytes, file_cut, None).0
}

/// One attachment of a mail: its name and bytes.
pub fn attachment(bytes: &[u8], index: usize) -> Option<(String, Vec<u8>)> {
    read_mail(bytes, false, Some(index)).1.into_iter().nth(index).map(|(a, data)| (a.name, data))
}

// ───────────────────────── the routes ─────────────────────────

fn is_mail(path: &std::path::Path) -> bool {
    fileflop_shared::model::ext_of(&fileflop_shared::model::shown_name(path)) == "eml"
}

/// The bytes of a mail file (sealed ones opened), at most `MOST_BYTES`; and whether there was more.
fn read_file(path: &std::path::Path) -> Result<(Vec<u8>, bool), Answer> {
    if !is_mail(path) || !path.is_file() {
        return Err(bad("Only mail files (.eml) are read here."));
    }
    let (f, _) = crate::sealed::open_any(path).map_err(api::unread)?;
    let mut bytes = Vec::new();
    f.take(MOST_BYTES + 1).read_to_end(&mut bytes).map_err(|e| bad(format!("This file couldn't be read: {e}")))?;
    let cut = bytes.len() as u64 > MOST_BYTES;
    bytes.truncate(MOST_BYTES as usize);
    Ok((bytes, cut))
}

/// `GET /api/mail-file?root=&path=`: the head, text and attachments of a mail file.
pub fn show(req: Request, app: &App, user: &User) {
    let r = (|| {
        let (p, path) = api::item_of(&req, app, user)?;
        if p.lent() {
            crate::collection_share::noted(user, &p, &path, true);
        }
        let (bytes, cut) = read_file(&path)?;
        Ok(shown(&bytes, cut))
    })();
    reply(req, r);
}

/// `GET /api/mail-file/part?root=&path=&index=`: one attachment, as a download (never shown by the browser),
/// with the right to download.
pub fn part(req: Request, app: &App, user: &User) {
    let found = (|| {
        need(api::rights(app, user).download, api::NO_DOWNLOAD)?;
        let (p, path) = api::item_of(&req, app, user)?;
        let index: usize = api::q(&req, "index").parse().map_err(|_| bad("Which attachment?"))?;
        let (bytes, _) = read_file(&path)?;
        let (name, data) = attachment(&bytes, index).ok_or_else(|| problem(404, "That attachment isn't in this mail."))?;
        if p.lent() {
            crate::collection_share::noted(user, &p, &path, false);
        } else {
            crate::log::file(user, crate::log::Kind::Download, &crate::log::shown_place(&p.root), &format!("{} ({name})", p.virt(&path).to_string_lossy()));
        }
        Ok((name, data))
    })();
    match found {
        Ok((name, data)) => {
            let len = data.len() as u64;
            crate::share::send_from(req, std::io::Cursor::new(data), len, None, &name)
        }
        Err(a) => respond(req, a),
    }
}

/// `POST /api/mail-file/save`: one attachment saved in the folder the mail is in, as an upload is (the right
/// to upload, the room left, a free name, encrypted where files are).
pub fn save(mut req: Request, app: &App, user: &User) {
    let r = (|| {
        let ask: MailAttachmentSave = read_json(&mut req)?;
        let path_text = ask.path.to_string_lossy().to_string();
        let dir = ask.path.parent().map(|d| d.to_string_lossy().to_string()).unwrap_or_else(|| "/".into());
        // (Checked first with a name that is surely fine; the real one is made safe below.)
        let (p, top) = api::upload_target(app, user, &ask.root, &dir, "attachment")?;
        let mail = p.find(&path_text)?;
        let (bytes, _) = read_file(&mail)?;
        let (name, data) = attachment(&bytes, ask.index).ok_or_else(|| problem(404, "That attachment isn't in this mail."))?;
        let like = crate::sealed::target(&top.join(&name)).map_err(bad)?;
        let left = api::room_for_upload(app, &p, Some(data.len() as u64))?;
        if let Some((left, limit)) = left.filter(|(l, _)| data.len() as u64 > *l) {
            return Err(api::no_room(&p, left, limit));
        }
        let scratch = api::Scratch::new()?;
        let tmp = scratch.0.join("attachment");
        let room = |e: String| problem(500, &format!("The server has no room to work: {e}"));
        let mut w = crate::sealed::create(&tmp, &like).map_err(room)?;
        std::io::Write::write_all(&mut w, &data).map_err(|e| room(e.to_string()))?;
        w.finish().map_err(|e| room(e.to_string()))?;
        crate::room::came_in(&p.base, data.len() as u64);
        let made = crate::ops::place_written(&tmp, &top, &name).map_err(|e| problem(500, &e))?;
        Ok(api::uploaded(app, user, &crate::http::page_of(&req), &p, &top, &made, None, true))
    })();
    reply(req, r);
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn heads_are_decoded() {
        assert_eq!(decode_words("=?utf-8?B?R3LDvMOfZQ==?= aus =?ISO-8859-1?Q?K=F6ln?="), "Grüße aus Köln");
        assert_eq!(decode_words("=?utf-8?Q?a_b?= =?utf-8?Q?c?="), "a bc");
        assert_eq!(decode_words("plain =?bad"), "plain =?bad");
        assert_eq!(decode_words("=?windows-1252?Q?=80_5?="), "€ 5");
        assert_eq!(decode_words("=?iso-8859-15?Q?=A4?="), "€");
        assert_eq!(decode_words("a\r\nb"), "a  b");
    }

    fn mail() -> Vec<u8> {
        "From: =?utf-8?Q?Alice_M=C3=BCller?= <alice@example.com>\r\nTo: bob@example.com\r\nCc: carol@example.com\r\nDate: Thu, 17 Dec 2026 09:00:00 +0000\r\nSubject: =?utf-8?B?UGxhbnMgZsO8ciBkZW4gR2FydGVu?=\r\nMIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=\"outer\"\r\n\r\nThis is a multi-part message.\r\n--outer\r\nContent-Type: multipart/alternative; boundary=inner\r\n\r\n--inner\r\nContent-Type: text/plain; charset=iso-8859-1\r\nContent-Transfer-Encoding: quoted-printable\r\n\r\nHallo Bob,\r\ndie Beete sind fertig. Gr=FC=DFe=\r\n!\r\n--inner\r\nContent-Type: text/html; charset=utf-8\r\n\r\n<p>Hallo <b>Bob</b></p><img src=\"https://example.com/x.png\">\r\n--inner--\r\n--outer\r\nContent-Type: application/pdf; name=\"plan.pdf\"\r\nContent-Disposition: attachment; filename*=utf-8''Plan%20f%C3%BCr%20%2E%2E%2Fevil.pdf\r\nContent-Transfer-Encoding: base64\r\n\r\nJVBERi0x\r\nLjQK\r\n--outer\r\nContent-Type: text/plain\r\nContent-Disposition: attachment; filename=\"../../.fileflop\"\r\n\r\nsecret\r\n--outer--\r\n".as_bytes().to_vec()
    }

    #[test]
    fn a_multipart_mail_gives_its_head_text_and_attachments() {
        let m = shown(&mail(), false);
        assert_eq!(m.from, "Alice Müller <alice@example.com>");
        assert_eq!(m.subject, "Plans für den Garten");
        assert_eq!(m.cc, "carol@example.com");
        assert_eq!(m.body, "Hallo Bob,\ndie Beete sind fertig. Grüße!");
        assert!(!m.from_html);
        assert_eq!(m.attachments.len(), 2);
        // Names are only names: the last part, nothing hidden, Fileflop's own refused.
        assert_eq!(m.attachments[0].name, "evil.pdf");
        assert_eq!(m.attachments[0].size, 9);
        assert_eq!(m.attachments[1].name, "fileflop");
        let (name, data) = attachment(&mail(), 0).unwrap();
        assert_eq!((name.as_str(), data.as_slice()), ("evil.pdf", b"%PDF-1.4\n".as_slice()));
        assert!(attachment(&mail(), 7).is_none());
    }

    #[test]
    fn html_alone_is_shown_as_text_never_as_html() {
        let m = shown(b"Subject: x\nContent-Type: text/html\n\n<html><head><style>p{}</style><script>alert(1)</script></head><body><p>One &amp; two</p><p>Three<br>four</p><img src=\"https://example.com/t.png\"></body></html>", false);
        assert!(m.from_html);
        assert_eq!(m.body, "One & two\n\nThree\nfour");
        assert!(!m.body.contains('<') && !m.body.contains("example.com"));
    }

    #[test]
    fn charsets_are_read() {
        assert_eq!(decode_charset(&[0x93, 0x68, 0x69, 0x94], "windows-1252"), "“hi”");
        assert_eq!(decode_charset(&[0xE9], "ISO-8859-1"), "é");
        assert_eq!(decode_charset("é".as_bytes(), "UTF-8"), "é");
        assert_eq!(decode_charset(&[0xFF], "unknown"), "\u{fffd}");
    }

    /// Hostile mails: deep nesting, many parts, broken encodings, no end. Nothing panics, all is bounded.
    #[test]
    fn hostile_mails_are_bounded() {
        let mut deep = String::new();
        for i in 0..2000 {
            deep.push_str(&format!("Content-Type: multipart/mixed; boundary=b{i}\n\n--b{i}\n"));
        }
        let m = shown(deep.as_bytes(), false);
        assert!(m.attachments.is_empty());
        let mut many = String::from("Content-Type: multipart/mixed; boundary=x\n\n");
        for _ in 0..5000 {
            many.push_str("--x\nContent-Type: application/octet-stream\n\nab\n");
        }
        assert!(shown(many.as_bytes(), false).attachments.len() <= MOST_PARTS);
        for odd in [&b""[..], b"\n\n", b"Content-Type: multipart/mixed; boundary=\"\"\n\n--\n", b"Content-Transfer-Encoding: base64\n\n!!!=", b"Content-Transfer-Encoding: quoted-printable\n\n=\n=Z", b"Subject: =?utf-8?B?\xff\xfe?=\n\n\xff", b"Content-Type: text/html\n\n<a <b &#99999999; &#x110000; <script>"] {
            let _ = shown(odd, false);
        }
        assert_eq!(html_to_text("&#99999999;<"), "&#99999999;");
    }

    #[test]
    fn names_are_made_safe() {
        assert_eq!(safe_name("../../etc/passwd", "a"), "passwd");
        assert_eq!(safe_name("C:\\x\\y.txt", "a"), "C__x_y.txt");
        assert_eq!(safe_name(".hidden", "a"), "hidden");
        assert_eq!(safe_name(".fileflop", "a"), "fileflop");
        assert_eq!(safe_name("...", "a"), "a");
        assert_eq!(safe_name("", "a"), "a");
        assert_eq!(safe_name("..", "a"), "a");
        assert_eq!(safe_name("a\u{0}b", "x"), "a_b");
    }

    /// Through the whole server (from `the_server_lets_in_only_who_signed_in`): reading a mail, an attachment as a
    /// download with the right, saved beside it as an upload is (the right, the quota, the header, never a key).
    pub(crate) fn mail_files_hold(port: u16, home: &str, session: &str, member: &str) {
        use crate::tests::ask;
        use fileflop_shared::api::{KeyAnswer, State, CHANGE_HEADER};
        let text = |b: &[u8]| String::from_utf8_lossy(b).to_string();
        let admin = [("Cookie", session), (CHANGE_HEADER, "admin-page"), ("Content-Type", "application/json")];
        let riley = [("Cookie", member), (CHANGE_HEADER, "riley-page"), ("Content-Type", "application/json")];
        let state = serde_json::from_slice::<State>(&ask(port, "GET", "/api/state", &[("Cookie", member)], b"").2).unwrap();
        let riley_home = state.roots.iter().find(|r| r.kind == fileflop_shared::api::RootKind::Home).unwrap().id.clone();
        let riley_id = riley_home.trim_start_matches("home-").to_string();
        let up = |who: &[(&str, &str)], place: &str, name: &str, body: &[u8]| {
            let (status, _, b) = ask(port, "POST", &format!("/api/upload?root={place}&dir=/&name={name}"), who, body);
            assert_eq!(status, 200, "{name}: {}", text(&b));
        };
        up(&admin, home, "Garden.eml", &mail());
        up(&admin, home, "not-mail.txt", b"plain");

        let (status, _, b) = ask(port, "GET", &format!("/api/mail-file?root={home}&path=/Garden.eml"), &[("Cookie", session)], b"");
        assert_eq!(status, 200, "{}", text(&b));
        let m: MailShown = serde_json::from_slice(&b).unwrap();
        assert_eq!(m.subject, "Plans für den Garten");
        assert_eq!(ask(port, "GET", &format!("/api/mail-file?root={home}&path=/not-mail.txt"), &[("Cookie", session)], b"").0, 400);
        assert_eq!(ask(port, "GET", &format!("/api/mail-file?root={home}&path=/../outside.txt"), &[("Cookie", session)], b"").0 / 100, 4);
        assert_eq!(ask(port, "GET", &format!("/api/mail-file?root={home}&path=/Garden.eml"), &[], b"").0, 401);

        // An attachment: a download, never something the browser shows.
        let (status, head, body) = ask(port, "GET", &format!("/api/mail-file/part?root={home}&path=/Garden.eml&index=0"), &[("Cookie", session)], b"");
        assert_eq!((status, body.as_slice()), (200, b"%PDF-1.4\n".as_slice()));
        assert!(head.contains("application/octet-stream") && head.contains("attachment") && head.contains("evil.pdf"), "{head}");
        assert_eq!(ask(port, "GET", &format!("/api/mail-file/part?root={home}&path=/Garden.eml&index=9"), &[("Cookie", session)], b"").0, 404);

        // Saved beside the mail, under its cleaned name, twice gives a second name.
        let save = |who: &[(&str, &str)], place: &str, index: usize| {
            let (status, _, b) = ask(port, "POST", "/api/mail-file/save", who, format!(r#"{{"root":"{place}","path":"/Garden.eml","index":{index}}}"#).as_bytes());
            (status, text(&b))
        };
        let (status, said) = save(&admin, home, 0);
        assert!(status == 200 && said.contains("Added \\\"evil.pdf\\\""), "{status} {said}");
        let (status, said) = save(&admin, home, 0);
        assert!(status == 200 && said.contains("evil (2).pdf"), "{status} {said}");
        let (_, _, listed) = ask(port, "GET", &format!("/api/file?root={home}&path=/evil.pdf&mode=raw"), &[("Cookie", session)], b"");
        assert_eq!(listed, b"%PDF-1.4\n");
        // Without the page's header: refused, nothing made.
        let (status, _) = save(&[("Cookie", session), ("Content-Type", "application/json")], home, 1);
        assert_eq!(status, 403);
        assert_eq!(ask(port, "GET", &format!("/api/file?root={home}&path=/fileflop&mode=raw"), &[("Cookie", session)], b"").0, 404);
        // Never with a key, even one that may change things.
        let (status, _, body) = ask(port, "POST", "/api/keys", &admin, br#"{"Make":{"name":"script","change":true,"last_day":""}}"#);
        assert_eq!(status, 200);
        let bearer = format!("Bearer {}", serde_json::from_slice::<KeyAnswer>(&body).unwrap().made.unwrap());
        let by_key = [("Authorization", bearer.as_str()), (CHANGE_HEADER, "script"), ("Content-Type", "application/json")];
        assert_eq!(save(&by_key, home, 1).0, 403);
        assert_eq!(ask(port, "GET", &format!("/api/mail-file?root={home}&path=/Garden.eml"), &[("Authorization", bearer.as_str())], b"").0, 403);
        // Someone else's place: not theirs.
        assert_eq!(save(&riley, home, 0).0, 404);

        // Riley without the right to upload, then over a quota, then without the right to download.
        up(&riley, &riley_home, "Garden.eml", &mail());
        // (Riley's files hold more than 1 MB with this one, so nothing more fits once the quota is 1 MB.)
        up(&riley, &riley_home, "filler.bin", &vec![b'f'; 900_000]);
        let rights = |r: &str| ask(port, "POST", "/api/admin", &admin, format!(r#"{{"SetRights":{{"id":"{riley_id}","group":false,"rights":{r}}}}}"#).as_bytes()).0;
        assert_eq!(rights(r#"{"upload":false}"#), 200);
        let (status, said) = save(&riley, &riley_home, 0);
        assert!(status == 403 && said.contains("may not upload"), "{status} {said}");
        assert_eq!(rights(r#"{"space_mb":1}"#), 200);
        let (status, said) = save(&riley, &riley_home, 0);
        assert!(status == 403 && said.contains("doesn't fit"), "{status} {said}");
        assert_eq!(rights(r#"{"download":false}"#), 200);
        assert_eq!(ask(port, "GET", &format!("/api/mail-file/part?root={riley_home}&path=/Garden.eml&index=0"), &[("Cookie", member)], b"").0, 403);
        // (Looking at it stays.)
        assert_eq!(ask(port, "GET", &format!("/api/mail-file?root={riley_home}&path=/Garden.eml"), &[("Cookie", member)], b"").0, 200);
        assert_eq!(rights("{}"), 200);
        let _ = ask(port, "POST", "/api/op", &riley, format!(r#"{{"root":"{riley_home}","op":{{"Delete":{{"paths":["/filler.bin","/Garden.eml"]}}}}}}"#).as_bytes());
    }
}
