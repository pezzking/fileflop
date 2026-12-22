//! The control panel's own things on the server (plan 022): switches for whole features, this Fileflop's
//! name and looks, and every sharing link of everyone in one list.
//!
//! - A switch that is off binds everyone, admins too, and is checked here at every request (`gate`,
//!   `comments_on`, `links_on`), not only hidden in the page. What exists is kept: links, comments and pads
//!   are back as they were when it is switched on again.
//! - The name, the picture and the default theme are the only things anyone gets before signing in
//!   (`Looks`). The picture is a PNG or JPEG an admin gives; it is checked, decoded, made small and kept as a
//!   PNG of Fileflop's own making (`config/picture.png`), so nothing of the file as given is ever served.
//! - An admin sees other people's links by an id made from the token and the token's first characters,
//!   never the whole token, and ends one by that id.

use crate::accounts::{Accounts, User};
use crate::http::{json, problem, respond, Answer, App};
use crate::model;
use crate::store::{self, Meta};
use fileflop_shared::api::{AdminOp, Features, LinkInfo, LogEvent, LogKind, Looks, MOST_PICTURE};
use fileflop_shared::meta::{valid_name, ServerSettings, MOST_LINK_DAYS, THEME_IDS};
use sha2::{Digest, Sha256};
use std::path::PathBuf;
use tiny_http::{Request, Response};

pub const LINKS_OFF: &str = "Sharing links are switched off here.";
pub const PADS_OFF: &str = "The Scratchpad is switched off here.";
pub const COMMENTS_OFF: &str = "Comments are switched off here.";
pub const FOLDERS_OFF: &str = "Uploading folders is switched off here. Files can still be uploaded one by one.";
pub const EDITING_OFF: &str = "Editing in the browser is switched off here. An admin can switch it on in the control panel, on the Features page.";
pub const DOCUMENTS_OFF: &str = "Working inside documents is switched off here for agents. An admin can switch it on in the control panel, on the Features page.";

/// A picture is at most this many pixels wide and high as given, and is kept at most this big.
const MOST_PIXELS: u32 = 4096;
const KEPT_EDGE: u32 = 256;
/// Characters of a token an admin sees.
const TOKEN_START: usize = 4;

// ───────────────────────── switches ─────────────────────────

/// Refuses a request to a feature that is switched off: the Scratchpad (every `pad…` route), an upload into
/// new folders (`sub`), editing (`edit`, `edit/save`), and agents working inside documents (`mcp/documents`,
/// asked by mcp_crafts.rs). Called for every signed-in `/api` request, with a key too.
pub fn gate(app: &App, route: &str, sub: &str) -> Result<(), Answer> {
    let s = app.settings.lock().unwrap();
    if route.starts_with("pad") && !s.pads {
        return Err(problem(403, PADS_OFF));
    }
    if route == "upload" && !sub.trim().is_empty() && !s.folder_uploads {
        return Err(problem(403, FOLDERS_OFF));
    }
    if (route == "edit" || route.starts_with("edit/")) && !s.editing {
        return Err(problem(403, EDITING_OFF));
    }
    if route == "mcp/documents" && !s.agent_documents {
        return Err(problem(403, DOCUMENTS_OFF));
    }
    Ok(())
}

/// Editing in the browser is on (the framing page and the editors' files ask too, not only `/api`).
pub fn editing_on(app: &App) -> Result<(), Answer> {
    if app.settings.lock().unwrap().editing {
        Ok(())
    } else {
        Err(problem(403, EDITING_OFF))
    }
}

pub fn comments_on(app: &App) -> Result<(), Answer> {
    if app.settings.lock().unwrap().comments {
        Ok(())
    } else {
        Err(problem(403, COMMENTS_OFF))
    }
}

/// The server's settings as the page is told them: the days of new links as the environment sets them,
/// when it does.
pub fn settings_shown(app: &App) -> ServerSettings {
    let mut s = app.settings.lock().unwrap().clone();
    s.link_days = link_days(app, &s);
    s.addresses = addresses_on(app);
    s
}

/// Whether every place has an address in the browser (plan 052): `FILEFLOP_ADDRESSES`, else the control panel's.
pub fn addresses_on(app: &App) -> bool {
    let from_env = app.accounts.lock().unwrap().env.addresses;
    from_env.unwrap_or_else(|| app.settings.lock().unwrap().addresses)
}

/// How many days new sharing links work now: `FILEFLOP_LINK_DAYS`, else the control panel's.
pub fn link_days(app: &App, s: &ServerSettings) -> u64 {
    app.accounts.lock().unwrap().env.link_days.unwrap_or(s.link_days).min(MOST_LINK_DAYS)
}

pub fn links_on(app: &App) -> Result<(), Answer> {
    if app.settings.lock().unwrap().sharing {
        Ok(())
    } else {
        Err(problem(403, LINKS_OFF))
    }
}

// ───────────────────────── sharing links of everyone ─────────────────────────

/// A folder sharing links can be made in.
pub struct LinkPlace {
    pub folder: PathBuf,
    /// As the log and the control panel name it: "alice's files", a section's or a mount's name.
    pub name: String,
    /// A home: whose it is (then every link in it is theirs).
    pub owner: Option<String>,
}

/// Every folder a link can be made in: homes, shared sections, mounts that are folders here (not FTP).
pub fn link_places(a: &Accounts) -> Vec<LinkPlace> {
    let mut v: Vec<LinkPlace> = a.users.iter().map(|u| LinkPlace { folder: u.home.clone(), name: format!("{}'s files", u.name), owner: Some(u.id.clone()) }).collect();
    v.extend(a.sections.iter().map(|s| LinkPlace { folder: s.folder.clone(), name: s.name.clone(), owner: None }));
    v.extend(a.mounts.iter().filter(|m| !m.kind.is_remote()).map(|m| LinkPlace { folder: m.folder.clone(), name: m.name.clone(), owner: None }));
    v
}

/// The folders whose links work now (`/s/`): every one of `link_places` but the homes of people who have no
/// own files at the moment (their links are kept, listed for admins, and work again when that is back).
pub fn link_places_in_use(a: &Accounts) -> Vec<PathBuf> {
    link_places(a).into_iter().filter(|p| p.owner.as_deref().and_then(|id| a.user(id)).is_none_or(|u| a.has_home(u))).map(|p| p.folder).collect()
}

/// Whether a link in `folder` may be used now: its maker (the home's owner for a link of before that named
/// none) still works, may make links and download, and still reaches that folder. While one of these isn't so,
/// the link doesn't work; it works again when it is so again. A link of before in a section or a mount,
/// that names no maker, keeps working as it did.
pub fn link_works(a: &Accounts, folder: &std::path::Path, link: &crate::store::Link) -> bool {
    let Some(place) = link_places(a).into_iter().find(|p| p.folder == folder) else { return false };
    let maker = if link.by.is_empty() { place.owner.clone() } else { Some(link.by.clone()) };
    let Some(maker) = maker else { return true };
    let Some(u) = a.user(&maker) else { return false };
    let rights = a.rights_of(&maker);
    if !u.works() || !rights.links || !rights.download {
        return false;
    }
    match &place.owner {
        Some(owner) => *owner == maker && a.has_home(u),
        None => a.roots_for(u).iter().any(|r| r.folder == folder),
    }
}

/// A link's id: made from its token, one way, so links of before need nothing new kept and the id can't
/// be turned back into the token.
pub fn link_id(token: &str) -> String {
    let mut h = Sha256::new();
    h.update(b"fileflop sharing link\0");
    h.update(token.as_bytes());
    h.finalize().iter().take(12).map(|b| format!("{b:02x}")).collect()
}

/// Every link of everyone, newest first.
pub fn all_links(a: &Accounts) -> Vec<LinkInfo> {
    let now = model::now();
    let name_of = |id: &str| a.user(id).map(|u| u.name.clone()).unwrap_or_default();
    let mut out = Vec::new();
    for place in link_places(a) {
        // (A folder that can't be reached right now has nothing to list.)
        if !place.folder.is_dir() {
            continue;
        }
        for l in Meta::load(&place.folder).links {
            let by = if !l.by.is_empty() { name_of(&l.by) } else { place.owner.as_deref().map(name_of).unwrap_or_default() };
            out.push(LinkInfo {
                id: link_id(&l.token),
                start: l.token.chars().take(TOKEN_START).collect(),
                by,
                place: place.name.clone(),
                path: format!("/{}", l.path.trim_start_matches('/')),
                made: l.created,
                ends: l.expires,
                ended: l.expired(now),
                downloads: l.downloads,
            });
        }
    }
    out.sort_by(|x, y| y.made.cmp(&x.made));
    out
}

/// `GET /api/links/all`: admins only.
pub fn links_for_admin(req: Request, app: &App, user: &User) {
    if !user.is_admin() {
        return respond(req, problem(403, "You may not do that."));
    }
    let a = app.accounts.lock().unwrap().clone();
    respond(req, json(&all_links(&a)));
}

/// Where the link with this id is: its place's name and its path, for the log.
fn find_link(a: &Accounts, id: &str) -> Option<(LinkPlace, String)> {
    link_places(a).into_iter().find_map(|p| {
        let path = Meta::load(&p.folder).links.into_iter().find(|l| link_id(&l.token) == id).map(|l| l.path)?;
        Some((p, path))
    })
}

/// Ends anyone's link by its id. The link is gone at once: `/s/` finds nothing.
fn end_link(app: &App, id: &str) -> Result<(), Answer> {
    let (place, _) = {
        let a = app.accounts.lock().unwrap();
        find_link(&a, id)
    }
    .ok_or_else(|| problem(404, "That link isn't there any more."))?;
    crate::with_meta(&place.folder, |meta| meta.links.retain(|l| link_id(&l.token) != id)).map_err(|e| problem(500, &e))
}

// ───────────────────────── name and looks ─────────────────────────

pub(crate) fn picture_path() -> PathBuf {
    store::config_dir().join("picture.png")
}

/// A picture as given, checked and made into the PNG that is kept: at most `MOST_PICTURE` bytes, a PNG or
/// a JPEG by its first bytes (an SVG, a web page or anything else is refused), at most `MOST_PIXELS` wide
/// and high as it says before it is decoded, then decoded whole and made at most `KEPT_EDGE` big.
pub fn checked_picture(bytes: &[u8]) -> Result<Vec<u8>, String> {
    if bytes.is_empty() {
        return Err("That file is empty.".into());
    }
    if bytes.len() > MOST_PICTURE {
        return Err(format!("That picture is too big: it may have at most {} KB.", MOST_PICTURE / 1024));
    }
    let format = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        image::ImageFormat::Png
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        image::ImageFormat::Jpeg
    } else {
        return Err("Only a PNG or JPEG picture can be used.".into());
    };
    let unreadable = || "That picture can't be read.".to_string();
    let reader = || image::ImageReader::with_format(std::io::Cursor::new(bytes), format);
    let (w, h) = reader().into_dimensions().map_err(|_| unreadable())?;
    if w == 0 || h == 0 || w > MOST_PIXELS || h > MOST_PIXELS {
        return Err(format!("That picture is too big: at most {MOST_PIXELS} by {MOST_PIXELS} pixels."));
    }
    let mut r = reader();
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MOST_PIXELS);
    limits.max_image_height = Some(MOST_PIXELS);
    limits.max_alloc = Some(128 * 1024 * 1024);
    r.limits(limits);
    let img = r.decode().map_err(|_| unreadable())?;
    let img = if w > KEPT_EDGE || h > KEPT_EDGE { img.thumbnail(KEPT_EDGE, KEPT_EDGE) } else { img };
    let mut png = Vec::new();
    img.to_rgba8().write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).map_err(|_| unreadable())?;
    Ok(png)
}

fn write_picture(png: &[u8]) -> Result<(), String> {
    let path = picture_path();
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    let tmp = path.with_extension("png.new");
    std::fs::write(&tmp, png).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &path).map_err(|e| e.to_string())
}

/// `GET /api/looks/picture`, for anyone: this Fileflop's own picture, a PNG; 404 when it has none.
pub fn picture(req: Request, app: &App) {
    let has = app.settings.lock().unwrap().picture > 0;
    match std::fs::read(picture_path()) {
        Ok(png) if has => respond(
            req,
            Response::from_data(png)
                .with_header(crate::share::header("Content-Type", "image/png"))
                .with_header(crate::share::header("Cache-Control", "no-cache"))
                .with_header(crate::share::header("Content-Security-Policy", "default-src 'none'")),
        ),
        _ => respond(req, problem(404, "This Fileflop has no picture of its own.")),
    }
}

/// What anyone may know before signing in.
pub fn looks(app: &App) -> Looks {
    let mut looks = Looks::of(&app.settings.lock().unwrap());
    // (One lock at a time.)
    (looks.languages, looks.language) = app.accounts.lock().unwrap().languages_now();
    let (light, dark) = first_themes();
    looks.auto_light = light.clone();
    looks.auto_dark = dark.clone();
    looks.sign_in_background = sign_in_background().to_string();
    looks.tab_icon = tab_icon(app).to_string();
    looks
}

/// The browser-tab icon handed out now (plan 050): `FILEFLOP_TAB_ICON`, else the control panel's; the logo only
/// while there is one, else the orange tile.
pub fn tab_icon(app: &App) -> &'static str {
    // (One lock at a time.)
    let from_env = app.accounts.lock().unwrap().env.tab_icon.clone();
    let s = app.settings.lock().unwrap();
    fileflop_shared::meta::tab_icon_now(from_env.as_deref(), &s.tab_icon, s.picture > 0)
}

/// `FILEFLOP_SIGN_IN_BACKGROUND`: `solid` (the theme's plain colour, also when not set) or `scenic` (a painted
/// sky over hills in the theme's colours). Read once; another word is said once and taken as `solid`.
fn sign_in_background() -> &'static str {
    static CHOSEN: std::sync::OnceLock<&'static str> = std::sync::OnceLock::new();
    CHOSEN.get_or_init(|| match std::env::var("FILEFLOP_SIGN_IN_BACKGROUND") {
        Ok(v) => background_named(&v).unwrap_or_else(|why| {
            eprintln!("fileflop: {why}");
            ""
        }),
        Err(_) => "",
    })
}

/// What a value of `FILEFLOP_SIGN_IN_BACKGROUND` means for the page: "" (plain) or "scenic".
fn background_named(value: &str) -> Result<&'static str, String> {
    match value.trim().to_lowercase().as_str() {
        "" | "solid" => Ok(""),
        "scenic" => Ok("scenic"),
        other => Err(format!("FILEFLOP_SIGN_IN_BACKGROUND is \"{other}\", which isn't a background: use solid or scenic. The plain one is used.")),
    }
}

/// `FILEFLOP_THEME_LIGHT` and `FILEFLOP_THEME_DARK`: the themes people start with who haven't chosen one,
/// on a light and on a dark system. Read once; a name that isn't a theme is said once and left out.
fn first_themes() -> &'static (String, String) {
    static THEMES: std::sync::OnceLock<(String, String)> = std::sync::OnceLock::new();
    THEMES.get_or_init(|| {
        let read = |name: &str| match std::env::var(name) {
            Ok(v) => first_theme(name, &v).unwrap_or_else(|why| {
                eprintln!("fileflop: {why}");
                String::new()
            }),
            Err(_) => String::new(),
        };
        (read("FILEFLOP_THEME_LIGHT"), read("FILEFLOP_THEME_DARK"))
    })
}

/// A theme's id from what the variable holds ("Harbour", " harbour "): empty for nothing.
fn first_theme(name: &str, value: &str) -> Result<String, String> {
    let id = value.trim().to_lowercase();
    if id.is_empty() {
        Ok(String::new())
    } else if id != "auto" && THEME_IDS.contains(&id.as_str()) {
        Ok(id)
    } else {
        Err(format!("{name}: \"{}\" isn't a theme; it is left out. The themes: {}.", value.trim(), THEME_IDS.iter().filter(|t| **t != "auto").copied().collect::<Vec<_>>().join(", ")))
    }
}

// ───────────────────────── the changes ─────────────────────────

/// Saves the settings with `change` made, and takes them as they are now; nothing changes when they
/// can't be saved.
fn change_settings(app: &App, change: impl FnOnce(&mut ServerSettings)) -> Result<(), Answer> {
    let mut s = app.settings.lock().unwrap();
    let mut next = s.clone();
    change(&mut next);
    store::save_settings(&next).map_err(|e| problem(500, &format!("The settings couldn't be saved: {e}")))?;
    *s = next;
    Ok(())
}

/// The control panel's own changes (admins only); None for every other change.
pub fn admin_op(app: &App, user: &User, op: &AdminOp) -> Option<Result<(), Answer>> {
    let only_admin = || if user.is_admin() { Ok(()) } else { Err(problem(403, "You may not do that.")) };
    let r = match op {
        AdminOp::SetFeatures(f) => only_admin().and_then(|_| {
            let f = f.clone();
            // (Addresses set by the environment: the switch as it is is taken, another is refused.)
            let locked = app.accounts.lock().unwrap().env.addresses;
            if locked.is_some_and(|on| on != f.addresses) {
                crate::env::not_set_by_it(&app.accounts.lock().unwrap(), fileflop_shared::env::ADDRESSES).map_err(|e| problem(400, &e))?;
            }
            change_settings(app, |s| {
                if locked.is_none() {
                    s.addresses = f.addresses;
                }
                s.sharing = f.sharing;
                s.pads = f.pads;
                s.comments = f.comments;
                s.folder_uploads = f.folder_uploads;
                s.editing = f.editing;
                s.updates = f.updates;
                s.agent_documents = f.agent_documents;
            })
        }),
        AdminOp::SetStart { start, everyone } => only_admin().and_then(|_| {
            change_settings(app, |s| s.start = start.clone())?;
            if *everyone {
                let people: Vec<String> = app.accounts.lock().unwrap().users.iter().map(|u| u.id.clone()).collect();
                match crate::store::forget_own(&people) {
                    0 => {}
                    n => return Err(problem(500, &format!("The defaults are saved, but the choices of {n} of {} people couldn't be changed.", people.len()))),
                }
            }
            Ok(())
        }),
        AdminOp::SetLooks { name, theme } => only_admin().and_then(|_| {
            let name = if name.trim().is_empty() { String::new() } else { valid_name(name).map_err(|e| problem(400, &e))? };
            let theme = theme.trim();
            let theme = if theme.is_empty() || theme == "auto" { String::new() } else if THEME_IDS.contains(&theme) { theme.to_string() } else { return Err(problem(400, "That theme isn't one of Fileflop's.")) };
            change_settings(app, |s| {
                s.name = name;
                s.theme = theme;
            })
        }),
        AdminOp::SetPicture { bytes } => only_admin().and_then(|_| {
            let png = checked_picture(bytes).map_err(|e| problem(400, &e))?;
            write_picture(&png).map_err(|e| problem(500, &format!("The picture couldn't be kept: {e}")))?;
            // (A new number, also within the same second, so every page fetches it again.)
            change_settings(app, |s| s.picture = model::now().max(s.picture + 1))
        }),
        AdminOp::RemovePicture => only_admin().and_then(|_| {
            change_settings(app, |s| s.picture = 0)?;
            let _ = std::fs::remove_file(picture_path());
            Ok(())
        }),
        AdminOp::EndLink { id } => only_admin().and_then(|_| end_link(app, id)),
        AdminOp::SetLinkDays { days } => only_admin().and_then(|_| {
            crate::env::not_set_by_it(&app.accounts.lock().unwrap(), fileflop_shared::env::LINK_DAYS).map_err(|e| problem(400, &e))?;
            if *days > MOST_LINK_DAYS {
                return Err(problem(400, &format!("A link can work for at most {MOST_LINK_DAYS} days. Choose 0 for links that don't end.")));
            }
            change_settings(app, |s| s.link_days = *days)
        }),
        AdminOp::SetTabIcon { icon } => only_admin().and_then(|_| {
            crate::env::not_set_by_it(&app.accounts.lock().unwrap(), fileflop_shared::env::TAB_ICON).map_err(|e| problem(400, &e))?;
            if !fileflop_shared::meta::TAB_ICONS.contains(&icon.as_str()) {
                return Err(problem(400, "That isn't one of the tab icons."));
            }
            if icon == "logo" && app.settings.lock().unwrap().picture == 0 {
                return Err(problem(400, "Upload a logo first: there is none to use as the tab icon."));
            }
            change_settings(app, |s| s.tab_icon = icon.clone())
        }),
        _ => return None,
    };
    Some(r)
}

fn on_off(on: bool) -> &'static str {
    if on {
        "on"
    } else {
        "off"
    }
}

/// How the control panel's own changes are noted in the activity log (`log::of_admin`, which holds the
/// accounts): never a token, never the picture.
pub fn noted(a: &Accounts, user: &User, op: &AdminOp) -> Option<LogEvent> {
    let mut e = LogEvent::new(LogKind::Settings);
    e.who = user.name.clone();
    e.who_id = user.id.clone();
    match op {
        AdminOp::SetFeatures(Features { sharing, pads, comments, folder_uploads, editing, updates, addresses, agent_documents }) => {
            e.detail = format!(
                "Switched features: sharing links {}, Scratchpad {}, comments {}, folder upload {}, editing in the browser {}, update check {}, addresses {}, agents inside documents {}",
                on_off(*sharing),
                on_off(*pads),
                on_off(*comments),
                on_off(*folder_uploads),
                on_off(*editing),
                on_off(*updates),
                on_off(*addresses),
                on_off(*agent_documents)
            );
        }
        AdminOp::SetStart { everyone, .. } => e.detail = if *everyone { "Set the view defaults, for everyone at once" } else { "Set the view defaults" }.into(),
        AdminOp::SetLooks { name, theme } => {
            let name = if name.trim().is_empty() { fileflop_shared::meta::DEFAULT_NAME.to_string() } else { name.trim().chars().take(fileflop_shared::meta::MOST_NAME).collect() };
            let theme = if theme.trim().is_empty() || theme == "auto" { "match system" } else { theme.trim() };
            e.detail = format!("Set the name to \"{name}\" and the theme to {theme}");
        }
        AdminOp::SetPicture { bytes } => e.detail = format!("Set a logo ({} KB as given)", bytes.len().div_ceil(1024)),
        AdminOp::RemovePicture => e.detail = "Reset the logo to default".into(),
        AdminOp::SetLinkDays { days: 0 } => e.detail = "New sharing links don't end".into(),
        AdminOp::SetLinkDays { days: 1 } => e.detail = "New sharing links work for 1 day".into(),
        AdminOp::SetLinkDays { days } => e.detail = format!("New sharing links work for {days} days"),
        AdminOp::SetTabIcon { icon } => e.detail = format!("Set the tab icon to {}", if fileflop_shared::meta::TAB_ICONS.contains(&icon.as_str()) { icon.as_str() } else { "another" }),
        AdminOp::EndLink { id } => {
            e.kind = LogKind::LinkEnded;
            e.detail = "in the control panel".into();
            if let Some((place, path)) = find_link(a, id) {
                e.place = place.name;
                e.paths.push(format!("/{}", path.trim_start_matches('/')));
            }
        }
        _ => return None,
    }
    Some(e)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::accounts::{Role, Section};
    use crate::tests::{ask, scratch};
    use fileflop_shared::api::{LogPage, State, CHANGE_HEADER};
    use fileflop_shared::meta::Link;

    fn png(w: u32, h: u32) -> Vec<u8> {
        let mut out = Vec::new();
        image::RgbaImage::from_pixel(w, h, image::Rgba([200, 80, 40, 255])).write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png).unwrap();
        out
    }

    fn jpeg(w: u32, h: u32) -> Vec<u8> {
        let mut out = Vec::new();
        image::RgbImage::from_pixel(w, h, image::Rgb([20, 120, 200])).write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Jpeg).unwrap();
        out
    }

    #[test]
    fn only_small_png_and_jpeg_pictures_are_taken() {
        for (what, given) in [("png", png(600, 300)), ("jpeg", jpeg(40, 40))] {
            let kept = checked_picture(&given).unwrap_or_else(|e| panic!("{what}: {e}"));
            assert!(kept.starts_with(b"\x89PNG"), "{what}: kept as a PNG");
            let img = image::load_from_memory(&kept).unwrap();
            assert!(img.width() <= KEPT_EDGE && img.height() <= KEPT_EDGE, "{what}: made small");
        }
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg"><script>alert(1)</script></svg>"#;
        assert!(checked_picture(svg).unwrap_err().contains("PNG or JPEG"));
        assert!(checked_picture(b"GIF89a....").is_err());
        assert!(checked_picture(b"").is_err());
        let mut big = png(4, 4);
        big.resize(MOST_PICTURE + 1, 0);
        assert!(checked_picture(&big).unwrap_err().contains("too big"));
        // A small file that says it is huge is refused before it is decoded.
        let mut huge = png(4, 4);
        huge[16..20].copy_from_slice(&100_000u32.to_be_bytes());
        assert!(checked_picture(&huge).is_err());
        // The right first bytes and nothing behind them.
        assert!(checked_picture(b"\x89PNG\r\n\x1a\nnot really").is_err());
        assert!(checked_picture(&[0xFF, 0xD8, 0xFF, 0xE0, 0, 0]).is_err());
    }

    #[test]
    fn link_ids_stand_for_tokens_without_giving_them() {
        let t = "AbCdEfGhIjKlMnOpQrStUv";
        assert_eq!(link_id(t), link_id(t));
        assert_ne!(link_id(t), link_id("AbCdEfGhIjKlMnOpQrStUw"));
        assert!(!link_id(t).contains("AbCd") && link_id(t).len() == 24);
    }

    #[test]
    fn every_link_of_everyone_old_ones_too() {
        let d = scratch("control-links");
        let mut a = Accounts::default();
        let alice = a.add_user("alice", "", None, Role::Admin, None, &d.join("homes")).unwrap();
        let riley = a.add_user("riley", "", None, Role::Member, None, &d.join("homes")).unwrap();
        let team = d.join("team");
        a.sections.push(Section { id: "s1".into(), name: "Team".into(), folder: team.clone(), encrypt: false, sealed: false, writable: true, everyone: true, groups: Vec::new(), quota_mb: 0 });
        for f in [&alice.home, &riley.home, &team] {
            std::fs::create_dir_all(f).unwrap();
        }
        // Files of before: links without who made them.
        let old = |token: &str, path: &str| format!(r#"{{"links":[{{"token":"{token}","path":"{path}","created":7,"expires":null,"downloads":2}}]}}"#);
        for (folder, token, path) in [(&riley.home, "RrRrRrRrRrRrRrRrRrRrRr", "plan.txt"), (&team, "TtTtTtTtTtTtTtTtTtTtTt", "Docs")] {
            std::fs::create_dir_all(folder.join(model::OWN_DIR)).unwrap();
            std::fs::write(folder.join(model::OWN_DIR).join("meta.json"), old(token, path)).unwrap();
        }
        let mut m = Meta::load(&team);
        m.links.push(Link { token: "NnNnNnNnNnNnNnNnNnNnNn".into(), path: "new.txt".into(), created: 9, expires: Some(1), downloads: 0, by: alice.id.clone() });
        m.save(&team).unwrap();

        let all = all_links(&a);
        assert_eq!(all.len(), 3);
        let text = serde_json::to_string(&all).unwrap();
        for t in ["RrRrRrRrRrRrRrRrRrRrRr", "TtTtTtTtTtTtTtTtTtTtTt", "NnNnNnNnNnNnNnNnNnNnNn"] {
            assert!(!text.contains(t), "no whole token");
        }
        let of = |start: &str| all.iter().find(|l| l.start == start).unwrap().clone();
        let (r, t, n) = (of("RrRr"), of("TtTt"), of("NnNn"));
        assert_eq!((r.by.as_str(), r.place.as_str(), r.path.as_str(), r.downloads), ("riley", "riley's files", "/plan.txt", 2), "a home's links are its owner's");
        assert_eq!((t.by.as_str(), t.place.as_str()), ("", "Team"), "in a section, an old link's maker isn't known");
        assert_eq!(n.by, "alice");
        assert!(n.ended && !r.ended && r.ends.is_none());
        assert_eq!(all[0].start, "NnNn", "newest first");
        // Noted by its place and path, never its token.
        let e = noted(&a, &alice, &AdminOp::EndLink { id: t.id.clone() }).unwrap();
        assert_eq!((e.kind, e.place.as_str(), e.paths.clone()), (LogKind::LinkEnded, "Team", vec!["/Docs".to_string()]));
        assert!(!serde_json::to_string(&e).unwrap().contains("TtTt"));
    }

    #[test]
    fn an_old_settings_file_loads_with_everything_on() {
        let root = scratch("control-settings");
        store::TEST_ROOT.with(|r| *r.borrow_mut() = Some(root.to_path_buf()));
        std::fs::create_dir_all(store::config_dir()).unwrap();
        std::fs::write(store::settings_path(), r#"{"sharing":true,"helpers":{}}"#).unwrap();
        let s = store::load_settings();
        assert!(s.sharing && s.pads && s.comments && s.folder_uploads && s.editing && s.updates);
        assert_eq!((s.shown_name(), s.theme.as_str(), s.picture), ("Fileflop", "", 0));
        // Kept before the tab icon could be chosen (plan 050): the orange tile.
        assert_eq!(fileflop_shared::meta::tab_icon_shown(&s.tab_icon, false), "orange");
        assert_eq!(Looks::of(&s).tab_icon, "orange");
        // A choice is kept; a page from before it never hears of it, and one that hears of nothing takes "".
        std::fs::write(store::settings_path(), r#"{"sharing":true,"tab_icon":"white"}"#).unwrap();
        assert_eq!(store::load_settings().tab_icon, "white");
        let old_looks: Looks = serde_json::from_str(r#"{"name":"x","picture":0,"theme":"","auto_light":"","auto_dark":"","languages":["en"],"language":"en"}"#).unwrap();
        assert_eq!(old_looks.tab_icon, "");
        // The first themes from the environment: a theme's id, however it is written; anything else is said.
        assert_eq!(first_theme("FILEFLOP_THEME_DARK", " Indigo "), Ok("indigo".to_string()));
        assert_eq!(first_theme("FILEFLOP_THEME_LIGHT", ""), Ok(String::new()));
        assert_eq!((background_named(" Scenic "), background_named("solid"), background_named("")), (Ok("scenic"), Ok(""), Ok("")));
        assert!(background_named("beach").unwrap_err().contains("solid or scenic"));
        for odd in ["auto", "pink", "sand; drop"] {
            let said = first_theme("FILEFLOP_THEME_LIGHT", odd).unwrap_err();
            assert!(said.starts_with("FILEFLOP_THEME_LIGHT") && said.contains("isn't a theme") && said.contains("harbour"), "{said}");
        }
        store::TEST_ROOT.with(|r| *r.borrow_mut() = None);
    }

    /// From the whole-server test, signed in as the admin (`session`) and as riley, a member (`member`):
    /// the switches, the name and looks, and the list of every link, on the server.
    pub(crate) fn the_control_panel_holds(port: u16, home: &str, session: &str, member: &str) {
        let prefs_of = |who: &str| serde_json::from_slice::<State>(&ask(port, "GET", "/api/state", &[("Cookie", who)], b"").2).unwrap().prefs;
        let admin = [("Cookie", session), (CHANGE_HEADER, "admin-page"), ("Content-Type", "application/json")];
        let riley = [("Cookie", member), (CHANGE_HEADER, "riley-page"), ("Content-Type", "application/json")];
        let me = [("Cookie", session)];
        let admin_op = |body: &str| ask(port, "POST", "/api/admin", &admin, body.as_bytes());
        let text = |b: &[u8]| String::from_utf8_lossy(b).to_string();
        let features = |sharing: bool, pads: bool, comments: bool, folders: bool| format!(r#"{{"SetFeatures":{{"sharing":{sharing},"pads":{pads},"comments":{comments},"folder_uploads":{folders}}}}}"#);
        let picture_op = |bytes: &[u8]| format!(r#"{{"SetPicture":{{"bytes":{}}}}}"#, serde_json::to_string(bytes).unwrap());

        // None of it for a member.
        for op in [features(false, false, false, false), r#"{"SetLooks":{"name":"Mine","theme":"moss"}}"#.into(), picture_op(&png(8, 8)), r#""RemovePicture""#.into(), r#"{"SetStart":{"start":{},"everyone":true}}"#.into(), r#"{"EndLink":{"id":"x"}}"#.into()] {
            assert_eq!(ask(port, "POST", "/api/admin", &riley, op.as_bytes()).0, 403, "{op}");
        }
        assert_eq!(ask(port, "GET", "/api/links/all", &[("Cookie", member)], b"").0, 403);
        assert_eq!(ask(port, "GET", "/api/links/all", &[], b"").0, 401);

        // Name and looks: given to anyone, and nothing else.
        assert_eq!(admin_op(r#"{"SetLooks":{"name":"<b>Team</b> files","theme":"moss"}}"#).0, 200);
        assert_eq!(admin_op(r#"{"SetLooks":{"name":"x","theme":"not-a-theme"}}"#).0, 400);
        assert_eq!(admin_op(&format!(r#"{{"SetLooks":{{"name":"{}","theme":""}}}}"#, "x".repeat(41))).0, 400);
        // (In the state, for anyone, also before signing in.)
        let looks = || -> serde_json::Value {
            let (status, _, body) = ask(port, "GET", "/api/state", &[], b"");
            assert_eq!(status, 200);
            serde_json::from_slice::<serde_json::Value>(&body).unwrap()["looks"].clone()
        };
        let v = looks();
        let mut keys: Vec<&String> = v.as_object().unwrap().keys().collect();
        keys.sort();
        assert_eq!(keys, ["auto_dark", "auto_light", "language", "languages", "name", "picture", "sign_in_background", "tab_icon", "theme"]);
        assert_eq!((v["name"].as_str(), v["theme"].as_str(), v["picture"].as_u64()), (Some("<b>Team</b> files"), Some("moss"), Some(0)));
        let out: State = serde_json::from_slice(&ask(port, "GET", "/api/state", &[], b"").2).unwrap();
        assert_eq!(out.looks.name, "<b>Team</b> files", "the sign-in page knows the name");

        // The picture: an SVG and a too big one refused; a PNG taken, served to anyone as a PNG.
        assert_eq!(ask(port, "GET", "/api/looks/picture", &[], b"").0, 404);
        let (status, _, body) = admin_op(&picture_op(br#"<svg xmlns="http://www.w3.org/2000/svg"></svg>"#));
        assert_eq!(status, 400, "{}", text(&body));
        let mut big = png(4, 4);
        big.resize(MOST_PICTURE + 10, 0);
        assert_eq!(admin_op(&picture_op(&big)).0, 400);
        assert_eq!(admin_op(&picture_op(&jpeg(300, 200))).0, 200);
        let (status, head, body) = ask(port, "GET", "/api/looks/picture", &[], b"");
        assert_eq!(status, 200);
        let head = head.to_ascii_lowercase();
        assert!(head.contains("content-type: image/png") && head.contains("x-content-type-options: nosniff"), "{head}");
        assert!(body.starts_with(b"\x89PNG"));
        assert!(looks()["picture"].as_u64().unwrap() > 0);
        assert_eq!(admin_op(r#""RemovePicture""#).0, 200);
        assert_eq!(ask(port, "GET", "/api/looks/picture", &[], b"").0, 404, "back to Fileflop's own");
        assert_eq!(admin_op(r#"{"SetLooks":{"name":"","theme":""}}"#).0, 200);
        assert_eq!(looks()["name"].as_str(), Some("Fileflop"));

        // The languages (plan 043): all five and English until an admin chooses; given before signing in too.
        assert_eq!((looks()["languages"].as_array().unwrap().len(), looks()["language"].as_str()), (5, Some("en")));
        let languages = |list: &[&str], default: &str| serde_json::to_string(&AdminOp::SetLanguages { languages: list.iter().map(|l| l.to_string()).collect(), default: default.into() }).unwrap();
        assert_eq!(ask(port, "POST", "/api/admin", &riley, languages(&["en"], "en").as_bytes()).0, 403);
        assert_eq!(admin_op(&languages(&[], "en")).0, 400, "at least one");
        assert_eq!(admin_op(&languages(&["en", "it"], "en")).0, 400, "only Fileflop's");
        assert_eq!(admin_op(&languages(&["en", "nl"], "de")).0, 400, "the default among them");
        assert_eq!(admin_op(&languages(&["de", "nl"], "nl")).0, 200);
        assert_eq!((looks()["languages"].clone(), looks()["language"].as_str()), (serde_json::json!(["nl", "de"]), Some("nl")));
        // A person's own language: one of Fileflop's, or none.
        let lang = |l: &str| ask(port, "POST", "/api/prefs", &riley, &serde_json::to_vec(&fileflop_shared::meta::Prefs { lang: l.into(), ..prefs_of(member) }).unwrap()).0;
        assert_eq!(lang("xx"), 400);
        assert_eq!(lang("fr"), 200, "kept even while not available: shown again when it is");
        assert_eq!(prefs_of(member).lang, "fr");
        assert_eq!(lang(""), 200);
        assert_eq!(admin_op(&languages(&["en", "nl", "de", "fr", "es"], "en")).0, 200);

        // How files are shown: people follow the admin's defaults until they choose themselves.
        let prefs = |who: &str| serde_json::from_slice::<State>(&ask(port, "GET", "/api/state", &[("Cookie", who)], b"").2).unwrap().prefs;
        let start = |details: bool, everyone: bool| {
            let start = fileflop_shared::start::Start { details, show_hidden: true, ..Default::default() };
            assert_eq!(admin_op(&serde_json::to_string(&AdminOp::SetStart { start, everyone }).unwrap()).0, 200);
        };
        let given = prefs(member);
        assert!(given.details && !given.show_hidden);
        start(false, false);
        assert!(!prefs(member).details && prefs(member).show_hidden && !prefs(session).details);
        let mine = fileflop_shared::start::chosen(&fileflop_shared::meta::Prefs { details: true, ..prefs(member) }, &prefs(member));
        assert_eq!(ask(port, "POST", "/api/prefs", &riley, &serde_json::to_vec(&mine).unwrap()).0, 200);
        assert!(prefs(member).details && prefs(member).show_hidden, "riley's own, and the default for the rest");
        start(false, true);
        assert!(!prefs(member).details, "everyone at once");
        assert_eq!(admin_op(r#"{"SetStart":{"start":{},"everyone":true}}"#).0, 200);

        // A file and a sharing link to it.
        let up = |name: &str, sub: &str, who: &[(&str, &str)]| ask(port, "POST", &format!("/api/upload?root={home}&dir=/&name={name}&sub={sub}"), who, b"SHARED BYTES");
        assert_eq!(up("cp.txt", "", &admin).0, 200);
        // Who made and changed it is known to the details panel, and stays with it under a new name.
        let detail = |name: &str| serde_json::from_slice::<fileflop_shared::api::Detail>(&ask(port, "GET", &format!("/api/detail?root={home}&path=/{name}"), &me, b"").2).unwrap();
        let d = detail("cp.txt");
        assert!(d.made.is_some_and(|t| t + 60 > model::now()) && d.made_by.is_some() && d.made_by == d.changed_by, "{d:?}");
        let rename = |from: &str, to: &str| ask(port, "POST", "/api/op", &admin, format!(r#"{{"root":"{home}","op":{{"Rename":{{"path":"/{from}","name":"{to}"}}}}}}"#).as_bytes()).0;
        assert_eq!(rename("cp.txt", "cp2.txt"), 200);
        assert_eq!(detail("cp2.txt").made_by, d.made_by);
        assert_eq!(rename("cp2.txt", "cp.txt"), 200);
        // The same for the list's columns, for the whole folder in one answer, as the details panel says it.
        let about: Vec<fileflop_shared::columns::About> = serde_json::from_slice(&ask(port, "GET", &format!("/api/list/about?root={home}&path=/"), &me, b"").2).unwrap();
        let cp = about.iter().find(|a| a.path == std::path::Path::new("/cp.txt")).unwrap_or_else(|| panic!("{about:?}"));
        assert!(cp.made_by == d.made_by && cp.changed_by == d.changed_by && Some(cp.created) == d.made, "{cp:?}");
        assert_eq!(ask(port, "GET", &format!("/api/list/about?root={home}&path=/cp.txt"), &me, b"").0, 404, "a file is no folder");
        let link = format!(r#"{{"root":"{home}","op":{{"Link":{{"path":"/cp.txt","days":null}}}}}}"#);
        assert_eq!(ask(port, "POST", "/api/op", &admin, link.as_bytes()).0, 200);
        let meta: Meta = serde_json::from_slice(&ask(port, "GET", &format!("/api/meta?root={home}"), &me, b"").2).unwrap();
        let token = meta.links.iter().find(|l| l.path == "cp.txt").unwrap().token.clone();
        assert_eq!(ask(port, "GET", &format!("/s/{token}/download"), &[], b"").2, b"SHARED BYTES");

        // A file of no known kind: its start says whether it is text (plan 035: the page downloads it when not).
        let text_of = |name: &str| serde_json::from_slice::<serde_json::Value>(&ask(port, "GET", &format!("/api/text?root={home}&path=/{name}"), &me, b"").2).unwrap();
        assert_eq!(ask(port, "POST", &format!("/api/upload?root={home}&dir=/&name=blob.dat"), &admin, b"\x00\x01made-up data").0, 200);
        assert_eq!(ask(port, "POST", &format!("/api/upload?root={home}&dir=/&name=Makefile"), &admin, b"all:\n\tcargo build\n").0, 200);
        let (blob, make) = (text_of("blob.dat"), text_of("Makefile"));
        assert_eq!((blob["binary"].as_bool(), blob["text"].as_str()), (Some(true), Some("")), "{blob}");
        assert_eq!(make["binary"].as_bool(), Some(false));
        assert!(make["text"].as_str().unwrap().contains("cargo build"));
        assert_eq!(text_of("cp.txt")["binary"].as_bool(), Some(false));

        // The days new links work (plan 035): admins only, at most ten years; everyone's page is told.
        let days_op = |days: u64| format!(r#"{{"SetLinkDays":{{"days":{days}}}}}"#);
        let told = |who: &str| serde_json::from_slice::<State>(&ask(port, "GET", "/api/state", &[("Cookie", who)], b"").2).unwrap().server;
        assert_eq!(told(member).link_days, 30, "30 until an admin chooses");
        assert_eq!(ask(port, "POST", "/api/admin", &riley, days_op(5).as_bytes()).0, 403);
        assert_eq!(admin_op(&days_op(3651)).0, 400);
        assert_eq!(admin_op(&days_op(14)).0, 200);
        assert_eq!((told(member).link_days, told(member).new_link_days()), (14, Some(14)));
        assert_eq!(admin_op(&days_op(0)).0, 200);
        assert_eq!(told(session).new_link_days(), None, "0: new links don't end");
        // A link made again (the quick share of a link that ended) keeps its address; only its last day changes.
        let again = format!(r#"{{"root":"{home}","op":{{"Link":{{"path":"/cp.txt","days":14}}}}}}"#);
        assert_eq!(ask(port, "POST", "/api/op", &admin, again.as_bytes()).0, 200);
        let meta: Meta = serde_json::from_slice(&ask(port, "GET", &format!("/api/meta?root={home}"), &me, b"").2).unwrap();
        let kept = meta.links.iter().find(|l| l.path == "cp.txt").unwrap();
        assert_eq!(kept.token, token);
        assert!(kept.expires.is_some_and(|t| t > model::now() + 13 * 86400));
        assert_eq!(admin_op(&days_op(30)).0, 200);
        let log: LogPage = serde_json::from_slice(&ask(port, "GET", "/api/log?kind=admin", &me, b"").2).unwrap();
        assert!(log.events.iter().any(|e| e.detail == "New sharing links don't end"), "noted in the log");

        // Sharing links off: none made, none answers; on again: the same link works.
        assert_eq!(admin_op(&features(false, true, true, true)).0, 200);
        let (status, _, body) = ask(port, "POST", "/api/op", &admin, link.as_bytes());
        assert_eq!((status, text(&body)), (403, LINKS_OFF.to_string()));
        assert_ne!(ask(port, "GET", &format!("/s/{token}/download"), &[], b"").0, 200);
        let st: State = serde_json::from_slice(&ask(port, "GET", "/api/state", &me, b"").2).unwrap();
        assert!(!st.rights.links && !st.server.sharing, "the page learns it, to hide the buttons");
        let out: State = serde_json::from_slice(&ask(port, "GET", "/api/state", &[], b"").2).unwrap();
        assert!(out.server.sharing, "before signing in, none of the switches is given");
        assert_eq!(admin_op(&features(true, true, true, true)).0, 200);
        assert_eq!(ask(port, "GET", &format!("/s/{token}/download"), &[], b"").2, b"SHARED BYTES");

        // Every link of everyone: no whole token, no password hash; ended by its id.
        let (status, _, body) = ask(port, "GET", "/api/links/all", &me, b"");
        assert_eq!(status, 200);
        let all_text = text(&body);
        assert!(!all_text.contains(&token) && !all_text.contains("argon2"), "{all_text}");
        let all: Vec<LinkInfo> = serde_json::from_slice(&body).unwrap();
        let mine = all.iter().find(|l| l.path == "/cp.txt").unwrap();
        assert_eq!((mine.by.as_str(), mine.start.as_str()), ("admin", &token[..TOKEN_START]));
        assert_eq!(admin_op(r#"{"EndLink":{"id":"nothere"}}"#).0, 404);
        assert_eq!(admin_op(&format!(r#"{{"EndLink":{{"id":"{}"}}}}"#, mine.id)).0, 200);
        assert_eq!(ask(port, "GET", &format!("/s/{token}/download"), &[], b"").0, 404, "ended");
        let log: LogPage = serde_json::from_slice(&ask(port, "GET", "/api/log?kind=links", &me, b"").2).unwrap();
        let ended = log.events.iter().find(|e| e.kind == LogKind::LinkEnded && e.detail == "in the control panel").expect("ending is noted");
        assert_eq!(ended.paths, vec!["/cp.txt".to_string()]);
        assert!(!serde_json::to_string(&log).unwrap().contains(&token));

        // Comments off: none read or written, none counted; on again: kept.
        let comment = format!(r#"{{"root":"{home}","path":"/cp.txt","op":{{"Add":{{"text":"Kept while off"}}}}}}"#);
        assert_eq!(ask(port, "POST", "/api/comment", &admin, comment.as_bytes()).0, 200);
        assert_eq!(admin_op(&features(true, true, false, true)).0, 200);
        assert_eq!(ask(port, "POST", "/api/comment", &admin, comment.as_bytes()).0, 403);
        let (status, _, body) = ask(port, "GET", &format!("/api/comments?root={home}&path=/cp.txt"), &me, b"");
        assert_eq!((status, text(&body)), (403, COMMENTS_OFF.to_string()));
        let meta: Meta = serde_json::from_slice(&ask(port, "GET", &format!("/api/meta?root={home}"), &me, b"").2).unwrap();
        assert!(meta.comments.is_empty(), "no counts while off");
        assert_eq!(admin_op(&features(true, true, true, true)).0, 200);
        let (status, _, body) = ask(port, "GET", &format!("/api/comments?root={home}&path=/cp.txt"), &me, b"");
        assert!(status == 200 && text(&body).contains("Kept while off"));

        // The Scratchpad off: none of it, for the admin neither; on again: there.
        assert_eq!(admin_op(&features(true, false, true, true)).0, 200);
        assert_eq!(ask(port, "GET", "/api/pads", &me, b"").0, 403);
        let (status, _, body) = ask(port, "POST", "/api/pad/new", &admin, br#"{"title":"Off","text":""}"#);
        assert_eq!((status, text(&body)), (403, PADS_OFF.to_string()));
        let st: State = serde_json::from_slice(&ask(port, "GET", "/api/state", &me, b"").2).unwrap();
        assert!(!st.rights.pad);
        assert_eq!(admin_op(&features(true, true, true, true)).0, 200);
        assert_eq!(ask(port, "GET", "/api/pads", &me, b"").0, 200);

        // A folder uploaded: its folders are made; off: refused, while a file alone still goes in.
        assert_eq!(up("a.txt", "Trip/Day%201", &admin).0, 200);
        // The answer holds the place's notes (here a comment's count), unless the page says it reads none.
        let notes = |extra: &str| serde_json::from_slice::<fileflop_shared::api::OpResult>(&ask(port, "POST", &format!("/api/upload?root={home}&dir=/&name=n.txt&sub=Trip{extra}"), &admin, b"N").2).unwrap().meta;
        assert!(!notes("").comments.is_empty());
        assert!(notes("&notes=no").comments.is_empty());
        assert_eq!(ask(port, "GET", &format!("/api/list?root={home}&path=/Trip/Day%201"), &me, b"").0, 200);
        for bad in ["..", "Trip/..", "Trip/.fileflop", "a%5Cb"] {
            assert_eq!(up("b.txt", bad, &admin).0, 400, "{bad}");
        }
        assert_eq!(up("cp.txt", "cp.txt", &admin).0, 400, "a file is no folder");
        assert_eq!(admin_op(&features(true, true, true, false)).0, 200);
        let (status, _, body) = up("c.txt", "Trip", &admin);
        assert_eq!((status, text(&body)), (403, FOLDERS_OFF.to_string()));
        assert_eq!(up("d.txt", "", &admin).0, 200, "files alone still");
        assert_eq!(admin_op(&features(true, true, true, true)).0, 200);
        assert_eq!(up("c.txt", "Trip", &admin).0, 200);
    }
}
