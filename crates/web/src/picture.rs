//! Takes a picture of the page without a browser (`fileflop --screenshot <file.png>`): draws the same
//! screens in a window that never takes the focus, asking a server on this computer, and saves what
//! was drawn as a PNG. For checking how a change looks; not part of the image.
//!
//! Test aids: FILEFLOP_SHOT_SIZE=WxH (default 1280x800) and FILEFLOP_SHOT_THEME=<a theme's id>
//! (default: Ember, the dark look of "Like the system"), FILEFLOP_SHOT_ZOOM=1.5,
//! FILEFLOP_SHOT_PLACE=settings, pads, panel (the control panel's list, in a small window) or panel:<page>
//! (a page of it: people, sign-in, sections, files) (the page to show), and FILEFLOP_SHOT_CLICK="x,y;x,y" (places clicked one
//! after the other before the picture, up to eight, in the page's own measure, to open a menu or a panel; "r:x,y" is a
//! right click), and
//! FILEFLOP_SHOT_SCROLL=600 (scrolls the page down that far after the clicks, to show what is lower; with
//! FILEFLOP_SHOT_SCROLL_SIDE=300 also that far to the right), and
//! FILEFLOP_SHOT_DRAG="x,y;x,y" (drags from the first place to the second after the clicks, or from the frame
//! FILEFLOP_SHOT_DRAG_AT; FILEFLOP_SHOT_COPY=1 then presses Ctrl/Cmd+C and writes out what was copied; with
//! FILEFLOP_SHOT_DRAG_HOLD=1 it isn't let go, so the picture shows the drag), and FILEFLOP_SHOT_AS=member (signed
//! in as a member, "riley", whom the admin adds first). On a page of the control panel, a few made-up people
//! are added first, for the table of people. FILEFLOP_SHOT_SHARE=1: the admin shares "Projects" with riley
//! (look only) and "Photos" with jo (to change) first, so "Shared with me" and "Shared by me"
//! (FILEFLOP_SHOT_PLACE=shared) have something to show. FILEFLOP_SHOT_COMMENTS=1: a few made-up comments
//! (the admin shares "Documents" with riley, and both write some), so the Comments tab and the count
//! marks have something to show.
//! With people (a page of the control panel, a member,
//! or sharing), two made-up groups and two shared sections are made too, and "Projects" is shared with a
//! group. FILEFLOP_SHOT_RIGHTS=off: riley may not upload, download, make links, share, use the Scratchpad or
//! empty the trash. FILEFLOP_SHOT_KEYS=1: a few made-up keys for other programs (Settings, panel:keys);
//! FILEFLOP_SHOT_KEYS=shown: also the box of an agent's new key, with a made-up key (=codex: for that one;
//! =setup: with what the setup for another says; =script-shown: a script's), =agent or =script: the form of one.
//! FILEFLOP_SHOT_LANG=nl|de|fr|es: the page in that language (this Fileflop's default and the admin's own).
//! FILEFLOP_SHOT_PLACE=sign-in-screen: signed out again, to see the sign-in screen (with FILEFLOP_SHOT_ENV=1 both
//! ways in; FILEFLOP_SIGN_IN_BACKGROUND=scenic for the painted background).
//! FILEFLOP_SHOT_PLACE=collection: the first of the sample collections, open. FILEFLOP_SHOT_PLACE=folder:<path>: that
//! folder ("/Projects/Website"; "/Music" is empty). FILEFLOP_SHOT_TILES=1: the files as tiles; FILEFLOP_SHOT_COLUMNS=1:
//! as columns.
//! FILEFLOP_SHOT_LINKS=1: the admin makes two sharing links first (for panel:links).
//! FILEFLOP_SHOT_LOOKS=1: this Fileflop is called "Team files" and has a made-up picture of its own.
//! FILEFLOP_SHOT_TAB_ICON=<orange|dark|white|plain|folder|logo>: that tab icon chosen (logo: with FILEFLOP_SHOT_LOOKS).
//! FILEFLOP_SHOT_FEATURES=off: sharing links, the Scratchpad, comments and folder uploads are switched off.
//! FILEFLOP_SHOT_FIELDS=1: two made-up sets of fields ("Invoice", tied to pdf, with one field taken out;
//! "Photo"), with values on "Invoice 0042.pdf" and "Dunes.jpg" (and, as a member, on a pdf of riley's own);
//! =columns: the list shows two of them as columns too. FILEFLOP_SHOT_PLACE=search:<words>: those searched.
//! FILEFLOP_SHOT_PLACE=search: the search for FILEFLOP_SHOT_SEARCH (default "shelves", a word inside a sample file).
//! FILEFLOP_SHOT_FIRST=sso or password: that way in alone on the sign-in screen, the other behind the small button.
//! FILEFLOP_SHOT_ALLOWED=alice,bob@example.com: people named who may sign in, with panel:sign-in.
//! FILEFLOP_SHOT_WAITING=1: "Others may ask for access" on, two made-up people of the directory waiting for approval
//! (panel:people) and one refused (panel:sign-in).
//! FILEFLOP_SHOT_SIGN_IN_ROWS=3 (or 150): that many made-up OIDC groups, LDAP groups (one DN long) and people who
//! may sign in; with FILEFLOP_SHOT_ENV=1 the groups are the environment's (the LDAP ones too), locked.
//! FILEFLOP_SHOT_ENV=1: made-up settings from the environment, shown locked (given by the server's picture.rs).
//! FILEFLOP_SHOT_FIND_SETTING=<words>: typed in the control panel's "Find a setting" field (with a panel place).
//! FILEFLOP_SHOT_EDITORS=1: the stand-in editor is set up (the server puts it in place), so text files have
//! "Edit in Samplecraft" and panel:files (Previews and editors; panel:editors opens it too) has one found.
//! FILEFLOP_SHOT_ENCRYPT=never|ask|zips|all (when downloads are encrypted), with ",password" a made-up default
//! password too. FILEFLOP_SHOT_DIALOG=encrypt|ask|made: the dialog of "Download encrypted…" (for "Photos"), the
//! one "Ask me every time" shows, or a made-up password made for a download; =delete|delete-many (move to the
//! trash, for one or three things), for-good|for-good-many (the second question before deleting for good),
//! rename, new-folder, zip, empty-trash, move ("Move to…"), new-folder-with, share-link, share-with, remote-delete,
//! welcome. FILEFLOP_SHOT_DIALOG_FIRST=<one of those>: that
//! dialog is shown first and FILEFLOP_SHOT_DIALOG takes its place a few frames later (a short dialog after a tall one).
//! FILEFLOP_SHOT_UPLOAD=start|one|finishing|many|failed|stopped|two: made-up uploads on the uploads card (nothing
//! is sent): just begun, one big file under way, all of it sent, a folder of 12 files, one of them refused,
//! stopped by Cancel, and two batches at once.
//! FILEFLOP_SHOT_PLACE=look:<path> or edit:<path>: a file looked at, or open in the text editor. Made-up text
//! files are put in "Notes" first for this: "Markdown sample.md" (every kind of block), "settings.json",
//! "broken.json" (with a mistake), "feed.xml", and a Keynote file "Spring talk.key" (only its first page's
//! picture). FILEFLOP_SHOT_MD=text: Markdown shown as its text. FILEFLOP_SHOT_AS_PDF=on: the page is told
//! LibreOffice is there and on (Previews and editors); =ready|making|big|slow|failed: also that state of the PDF
//! of all pages of the file looked at.
//! FILEFLOP_SHOT_PROGRAMS=1: made-up programs, an installer, a disk image, a "Makefile" and "seeds.dat" in
//! "Installers" (FILEFLOP_SHOT_PLACE=folder:/Installers), to see how each opens.
//! FILEFLOP_SHOT_MEDIA=1: made-up video and sound files in "Media" ("look:/Media/Morning song.mp3": what is
//! around the sound player); =cant: shown as files the browser can't play ("look:/Media/Evening walk.mkv").
//! FILEFLOP_SHOT_STALE=1: once the editor has the file, the file is changed behind it (as from another
//! tab), so a save is refused. FILEFLOP_SHOT_BIG=1: "Notes/big.md" and "Notes/big.json" of about 1.5 MB too.
//! FILEFLOP_SHOT_FIND=<words>: once the file is open, Ctrl+F is pressed and the words typed (finding in the
//! file looked at or edited), then the keys of FILEFLOP_SHOT_PRESS="F3;shift+F3;cmd+S;Enter;Escape;type:XX" (the
//! last types "XX"; "paste:a\nb" pastes two lines; "alt+ArrowDown" holds Alt; "copy" is Ctrl/Cmd+C as the
//! browser sends it, and what the page copies is written out as `copied: "…"`, never put on the clipboard), one after another; the clicks come after the first of them (the bar's "Aa" at 1280x800: "522,130" in the editor).
//! FILEFLOP_SHOT_HOMES=off: "My files" is switched off for members (with FILEFLOP_SHOT_AS=member: riley starts
//! in a section; with FILEFLOP_SHOT_ENV=1 the environment switches it off, locked on panel:features);
//! =nowhere: also every place for everyone becomes one for groups, and riley is in no group, so riley has
//! no place at all. FILEFLOP_SHOT_ORDER=1: the side list in a made-up order of the person's own (the places,
//! the fixed rows and the collections each turned around). A row being moved: FILEFLOP_SHOT_DRAG on a side
//! row with FILEFLOP_SHOT_DRAG_HOLD=1. FILEFLOP_SHOT_SIDE_DEFAULT=photos,trash: those rows are hidden by the admin's
//! defaults; FILEFLOP_SHOT_SIDE_HIDE=recent,pads: those rows the person hid themselves (names: photos, recent,
//! starred, shared, trash, shared-with-me, collections, folders, pads).
//! FILEFLOP_SHOT_PADS=1: ten made-up pads (FILEFLOP_SHOT_PLACE=pads opens the newest, "Meeting notes", with
//! Markdown, check lines and a long line; it and "Packing for the trip" are pinned); FILEFLOP_SHOT_PAD_VIEW="nowrap,preview,small|large":
//! how its text is shown; FILEFLOP_SHOT_PAD_FILTER=<words>: the list filtered by them.
//! FILEFLOP_SHOT_STORAGE=on: members may add external storage of their own (with FILEFLOP_SHOT_ENV=1 the
//! environment says so, locked on panel:features); =earlier: riley added an FTP server of their own ("Riley's
//! FTP", made up) while that was allowed, and it was switched off again; =own: the same, still allowed. A member's External storage tab in My
//! settings: FILEFLOP_SHOT_AS=member, FILEFLOP_SHOT_PLACE=settings and a click on the tab.
//! FILEFLOP_SHOT_PADS=pasted: as =shared, and two made-up "pictures" put into the pad that opens, as a paste does.
//! FILEFLOP_SHOT_PADS=shared: shared pads in the Scratchpad (the admin's "Trip plans", shared with riley and the
//! group "Kitchen"; riley's "Packing list", shared with the admin to read only); with FILEFLOP_SHOT_DIALOG_FIRST=none
//! and FILEFLOP_SHOT_DIALOG=pad-share, the share dialog of "Trip plans" once the list is read.
//! FILEFLOP_SHOT_COLLECTIONS=shared: the admin's sample collection "Website" shared with riley and the group
//! "Photographers", and riley's empty "Riley's picks" shared with the admin; FILEFLOP_SHOT_PLACE=collection:lent opens
//! the first collection someone shared with the person (collection:lent:<name>: then its folder of that name);
//! FILEFLOP_SHOT_DIALOG_FIRST=none and FILEFLOP_SHOT_DIALOG=collection-share: the share dialog of "Website".
//! FILEFLOP_SHOT_STARRED=1: a shared section "Team" for everyone, with made-up files, some of them starred, so the
//! Starred page (FILEFLOP_SHOT_PLACE=starred) shows stars of two places; =away: also a section "Archive" with a
//! star, whose folder is then taken away, so the page says its stars can't be read.
//! FILEFLOP_SHOT_ROOM=real (with FILEFLOP_SHOT_AS=member): riley may keep 1 MB and holds 920 KB, as the server counts it.
//! FILEFLOP_SHOT_ROOM=10|95|counting|disk|disk-full: made-up figures at the foot of the side list (10 % or 95 % of a
//! 50 GB quota, a quota not counted yet, a disk with no quota, nearly full); with ",sealed" or ",open" the lock says
//! encrypted or not, with ",converting" that what was there before is being encrypted now (room.rs).
//! FILEFLOP_SHOT_USAGE=full|counting|again|empty|cut|few (with FILEFLOP_SHOT_PLACE=panel:start): made-up figures on the
//! Overview's "What takes the room" (panel/overview.rs).
//! FILEFLOP_SHOT_ADDRESS=<address>: the page opened at that address (what follows `#`, address.rs), as a browser
//! would; `{home}` in it is the id of the first place ("/files/{home}/Projects?select=Website"). The address and
//! the tab's title the page ends at are written out.

use crate::app::FileflopApp;
use crate::net::{self, Body};
use crate::theme;
use eframe::egui;
use fileflop_shared::api::FirstRun;
use fileflop_shared::meta::Prefs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The picture is taken after this many frames at the earliest, so nothing is still fading in.
pub const FRAMES: u32 = 120;
/// If the page is still waiting for the server after this long, the picture is taken as it is.
const WAIT_FOR_SERVER: Duration = Duration::from_secs(25);
/// If the picture hasn't come back after this long, the try is given up.
const GIVE_UP: Duration = Duration::from_secs(60);

pub struct Picture {
    /// "http://127.0.0.1:<port>": a server that was started for this picture and has no accounts yet.
    pub server: String,
    /// Where the PNG goes.
    pub file: PathBuf,
    /// The first admin that is made on that server, with the sample files.
    pub name: String,
    pub password: String,
    /// A scratch folder of that server's, for made-up shared sections.
    pub sections: PathBuf,
}

type Outcome = Arc<Mutex<Option<Result<(), String>>>>;

/// Makes the first admin on the server as the page would, draws the page signed in, and saves the picture.
pub fn take(picture: Picture) -> Result<(), String> {
    net::connect(&picture.server)?;
    let first = FirstRun { name: picture.name.clone(), password: picture.password.clone(), samples: true };
    ask("/api/first", &first)?;
    let wanted = std::env::var("FILEFLOP_SHOT_THEME").unwrap_or_else(|_| theme::AUTO_DARK.to_string());
    let zoom = std::env::var("FILEFLOP_SHOT_ZOOM").ok().and_then(|z| z.parse().ok()).unwrap_or(1.0);
    if std::env::var("FILEFLOP_SHOT_PLACE").is_ok_and(|p| p.starts_with("panel")) {
        sample_people(&picture)?;
    }
    if std::env::var("FILEFLOP_SHOT_WAITING").is_ok() {
        sample_waiting(&picture)?;
    }
    let member = std::env::var("FILEFLOP_SHOT_AS").as_deref() == Ok("member");
    let share = std::env::var("FILEFLOP_SHOT_SHARE").is_ok();
    let password = format!("{}-member", picture.password);
    if member || share {
        ask("/api/admin", &fileflop_shared::api::AdminOp::AddPerson { maintainer: false, name: "riley".into(), display: "Riley".into(), password: password.clone(), admin: false })?;
    }
    if share {
        use fileflop_shared::api::{AdminOp, ShareOp};
        ask("/api/admin", &AdminOp::AddPerson { maintainer: false, name: "jo".into(), display: "Jo".into(), password: password.clone(), admin: false })?;
        ask("/api/share", &ShareOp::Give { path: "/Projects".into(), to: vec!["riley".into()], writable: false, groups: Vec::new() })?;
        ask("/api/share", &ShareOp::Give { path: "/Photos".into(), to: vec!["jo".into()], writable: true, groups: Vec::new() })?;
    }
    if std::env::var("FILEFLOP_SHOT_PLACE").is_ok_and(|p| p.starts_with("panel")) || member || share {
        sample_groups(&picture, share)?;
    }
    // (The Encryption page shows what a check found. With a key: also a storage "Vault" where new files are
    // encrypted and three were there before.)
    if std::env::var("FILEFLOP_SHOT_PLACE").as_deref() == Ok("panel:encryption") {
        if std::env::var("FILEFLOP_SHOT_SEALED").is_ok() {
            use fileflop_shared::api::{AdminOp, MountKind, NewMount};
            let vault = picture.sections.join("Vault");
            std::fs::create_dir_all(&vault).map_err(|e| e.to_string())?;
            for name in ["Contract.txt", "Budget.txt", "Notes.txt"] {
                std::fs::write(vault.join(name), "made-up").map_err(|e| e.to_string())?;
            }
            let none = String::new;
            ask("/api/admin", &AdminOp::AddMount(NewMount { name: "Vault".into(), kind: MountKind::Folder, folder: vault.to_string_lossy().to_string(), nfs_source: none(), ftp_host: none(), ftp_port: none(), ftp_user: none(), ftp_password: none(), ftp_dir: none(), s3: Default::default(), smb: Default::default(), encrypt: true, writable: true, everyone: true, for_groups: false, groups: Vec::new() }))?;
        }
        // (A section whose folder is inside that storage: shown under it.)
        if std::env::var("FILEFLOP_SHOT_SEALED").is_ok() {
            let inside = picture.sections.join("Vault").join("Contracts");
            std::fs::create_dir_all(&inside).map_err(|e| e.to_string())?;
            std::fs::write(inside.join("Lease.txt"), "made-up").map_err(|e| e.to_string())?;
            let _ = ask("/api/admin", &fileflop_shared::api::AdminOp::AddSection { name: "Contracts".into(), folder: inside.to_string_lossy().to_string(), writable: true, everyone: true, groups: Vec::new() });
        }
        ask("/api/admin", &fileflop_shared::api::AdminOp::Encryption(fileflop_shared::encryption::EncOp::Check))?;
        std::thread::sleep(std::time::Duration::from_millis(400));
    }
    let homes = std::env::var("FILEFLOP_SHOT_HOMES").unwrap_or_default();
    if let Some(first) = match std::env::var("FILEFLOP_SHOT_FIRST").as_deref() {
        Ok("sso") => Some(fileflop_shared::api::SignInFirst::Provider),
        Ok("password") => Some(fileflop_shared::api::SignInFirst::Password),
        _ => None,
    } {
        ask("/api/admin", &fileflop_shared::api::AdminOp::SetSignInFirst(first))?;
    }
    if let Ok(names) = std::env::var("FILEFLOP_SHOT_ALLOWED") {
        // (The groups are the environment's, when it gives them.)
        let given = std::env::var("FILEFLOP_SHOT_ENV").is_ok();
        ask("/api/admin", &fileflop_shared::api::AdminOp::SaveAccess { users: names.split(',').map(str::to_string).collect(), provider_groups: if given { "staff, design" } else { "staff" }.into(), directory_groups: String::new(), approval: None })?;
    }
    if let Some(n) = std::env::var("FILEFLOP_SHOT_SIGN_IN_ROWS").ok().and_then(|n| n.parse::<usize>().ok()) {
        ask("/api/admin", &made_up_sign_in_rows(n, std::env::var("FILEFLOP_SHOT_ENV").is_ok()))?;
    }
    if (homes == "off" && std::env::var("FILEFLOP_SHOT_ENV").is_err()) || homes == "nowhere" {
        ask("/api/admin", &fileflop_shared::api::AdminOp::SetMemberHomes { on: false })?;
    }
    if member && homes == "nowhere" {
        sample_nowhere()?;
    }
    let storage = std::env::var("FILEFLOP_SHOT_STORAGE").unwrap_or_default();
    if (storage == "on" && std::env::var("FILEFLOP_SHOT_ENV").is_err()) || storage == "earlier" || storage == "own" {
        ask("/api/admin", &fileflop_shared::api::AdminOp::SetMembersAddStorage { on: true })?;
    }
    if member && (storage == "earlier" || storage == "own") {
        sample_own_storage(&picture, &password, storage == "earlier")?;
    }
    if member && std::env::var("FILEFLOP_SHOT_RIGHTS").as_deref() == Ok("off") {
        use fileflop_shared::api::{AdminOp, Rights};
        let id = person_id("riley")?;
        let off = Rights { upload: false, download: false, links: false, share: false, pad: false, empty_trash: false, space_mb: 0 };
        ask("/api/admin", &AdminOp::SetRights { id, group: false, rights: off })?;
    }
    if std::env::var("FILEFLOP_SHOT_COMMENTS").is_ok() {
        sample_comments(&picture, &password, !(member || share))?;
    }
    if std::env::var("FILEFLOP_SHOT_KEYS").is_ok() {
        sample_keys(&picture)?;
    }
    if let Ok(how) = std::env::var("FILEFLOP_SHOT_STARRED") {
        sample_starred(&picture, how == "away")?;
    }
    if std::env::var("FILEFLOP_SHOT_MAIL").is_ok() {
        sample_mail(&picture)?;
    }
    sample_control_panel()?;
    if matches!(std::env::var("FILEFLOP_SHOT_PADS").as_deref(), Ok("shared") | Ok("pasted")) {
        sample_shared_pads(&picture, &password, !(member || share))?;
    }
    if std::env::var("FILEFLOP_SHOT_PLACE").is_ok_and(|p| p.starts_with("look:") || p.starts_with("edit:")) {
        sample_texts()?;
    }
    if std::env::var("FILEFLOP_SHOT_COLLECTIONS").is_ok() {
        sample_shared_collections(&picture, &password, !(member || share))?;
    }
    if std::env::var("FILEFLOP_SHOT_PROGRAMS").is_ok() {
        sample_programs()?;
    }
    if std::env::var("FILEFLOP_SHOT_MEDIA").is_ok() {
        sample_media()?;
    }
    let col_fields = if std::env::var("FILEFLOP_SHOT_FIELDS").is_ok() { sample_fields(&password, member)? } else { Vec::new() };
    let real_room = (member && std::env::var("FILEFLOP_SHOT_ROOM").as_deref() == Ok("real")).then(|| person_id("riley")).transpose()?;
    if let Some(id) = &real_room {
        // (Riley may keep 1 MB.)
        ask("/api/admin", &fileflop_shared::api::AdminOp::SetRights { id: id.clone(), group: false, rights: fileflop_shared::api::Rights { space_mb: 1, ..Default::default() } })?;
    }
    if member {
        // The page is drawn signed in as the member.
        ask("/api/sign-in", &serde_json::json!({ "name": "riley", "password": password }))?;
    }
    if let Some(id) = &real_room {
        // A file of 920 KB in riley's own files: the server counts 92 % of the quota.
        let home = format!("home-{id}");
        let url = net::url("/api/upload", &[("root", &home), ("dir", "/"), ("name", "Report.txt")]);
        match net::fetch_now("POST", &url, Body::Json("r".repeat(920_000)))? {
            (200..=299, _) => {}
            (status, b) => return Err(format!("The upload was refused ({status}): {}", String::from_utf8_lossy(&b))),
        }
    }
    // The files as a list, as a new person sees them; FILEFLOP_SHOT_TILES=1: as tiles; FILEFLOP_SHOT_COLUMNS=1: as columns.
    let grid = std::env::var("FILEFLOP_SHOT_TILES").is_ok();
    let columns = std::env::var("FILEFLOP_SHOT_COLUMNS").is_ok();
    let encrypt = std::env::var("FILEFLOP_SHOT_ENCRYPT").unwrap_or_default();
    let encrypt_mode = {
        use fileflop_shared::meta::EncryptDownloads as E;
        match encrypt.split(',').next().unwrap_or_default() {
            "ask" => E::Ask,
            "zips" => E::Zips,
            "all" => E::All,
            _ => E::Never,
        }
    };
    if encrypt.contains("password") {
        ask("/api/prefs/zip-password", &fileflop_shared::api::ZipPasswordSet { password: Some(format!("{password}-zip")) })?;
    }
    let side_order = if std::env::var("FILEFLOP_SHOT_ORDER").is_ok() { sample_order()? } else { Vec::new() };
    if std::env::var("FILEFLOP_SHOT_PADS").is_ok() {
        sample_pads()?;
    }
    // FILEFLOP_SHOT_PAD_VIEW="nowrap,preview,small|large": how a pad's text is shown.
    let pad_view = std::env::var("FILEFLOP_SHOT_PAD_VIEW").unwrap_or_default();
    let has = |w: &str| pad_view.split(',').any(|v| v.trim() == w);
    let pads_size = if has("small") { 0 } else if has("large") { 2 } else { 1 };
    // (Names of rows, as the picture program is told them.)
    let rows = |var: &str| -> std::collections::BTreeSet<String> {
        use fileflop_shared::order::*;
        let id = |n: &str| match n.trim() {
            "photos" => PHOTOS,
            "recent" => RECENT,
            "starred" => STARRED,
            "shared" => SHARED,
            "trash" => TRASH,
            "shared-with-me" => PART_SHARED,
            "collections" => PART_COLLECTIONS,
            "folders" => PART_FOLDERS,
            "pads" => fileflop_shared::start::PADS,
            _ => "",
        };
        std::env::var(var).unwrap_or_default().split(',').map(id).filter(|i| !i.is_empty()).map(String::from).collect()
    };
    if std::env::var("FILEFLOP_SHOT_SIDE_DEFAULT").is_ok() {
        ask("/api/admin", &fileflop_shared::api::AdminOp::SetStart { start: fileflop_shared::start::Start { side_hidden: rows("FILEFLOP_SHOT_SIDE_DEFAULT"), ..Default::default() }, everyone: false })?;
    }
    // (Without their own choice, the person follows the defaults.)
    let side_hidden = if std::env::var("FILEFLOP_SHOT_SIDE_HIDE").is_ok() { rows("FILEFLOP_SHOT_SIDE_HIDE") } else { rows("FILEFLOP_SHOT_SIDE_DEFAULT") };
    // FILEFLOP_SHOT_LANG=nl: the page in that language: this Fileflop's default (the sign-in screen, a member) and the admin's own.
    let lang = std::env::var("FILEFLOP_SHOT_LANG").unwrap_or_default();
    // (With FILEFLOP_SHOT_ENV=1 the environment sets the languages, locked.)
    // (Signed in as the member by now: their own choice only.)
    if !lang.is_empty() && std::env::var("FILEFLOP_SHOT_ENV").is_err() && !member {
        let all = fileflop_shared::words::LANGS.iter().map(|(c, _)| c.to_string()).collect();
        ask("/api/admin", &fileflop_shared::api::AdminOp::SetLanguages { languages: all, default: lang.clone() })?;
    }
    let mut prefs = Prefs { theme: wanted, side_hidden, zoom, grid, columns, col_fields, encrypt: encrypt_mode, side_order, pads_wrap: !has("nowrap"), pads_size, pads_preview: has("preview"), lang, ..Prefs::default() };
    shot_columns(&mut prefs);
    if prefs.col_made_by || prefs.col_changed_by {
        sample_made_here()?;
    }
    ask("/api/prefs", &prefs)?;

    let mut viewport = egui::ViewportBuilder::default()
        .with_title("Fileflop")
        .with_inner_size(window_size())
        // A check must never take the focus from what the person is doing.
        .with_active(false);
    #[cfg(target_os = "windows")]
    {
        viewport = viewport.with_window_level(egui::WindowLevel::AlwaysOnBottom);
    }
    #[cfg(not(target_os = "windows"))]
    {
        viewport = viewport.with_visible(true);
    }
    #[allow(unused_mut)]
    let mut options = eframe::NativeOptions { viewport, ..Default::default() };
    #[cfg(target_os = "macos")]
    {
        options.event_loop_builder = Some(Box::new(|builder| {
            use winit::platform::macos::EventLoopBuilderExtMacOS;
            builder.with_activate_ignoring_other_apps(false);
        }));
    }

    let outcome: Outcome = Arc::new(Mutex::new(None));
    let (file, seen) = (picture.file.clone(), outcome.clone());
    eframe::run_native(
        "fileflop",
        options,
        Box::new(move |cc| {
            // Nothing may still be fading in when the picture is taken.
            cc.egui_ctx.all_styles_mut(|s| s.animation_time = 0.0);
            Ok(Box::new(Taker { app: FileflopApp::new(&cc.egui_ctx), frames: 0, started: Instant::now(), asked: false, file, outcome: seen, clicks: clicks(), place_set: false, staled: false, dialog_at: None, pasted: false, walk: None, mount_edit: std::env::var("FILEFLOP_SHOT_EDIT_MOUNT").ok() }))
        }),
    )
    .map_err(|e| format!("The window for the picture couldn't be opened: {e}"))?;
    let result = outcome.lock().unwrap_or_else(|e| e.into_inner()).take();
    result.unwrap_or_else(|| Err("The window was closed before the picture was taken.".into()))
}

/// Made-up pads for the Scratchpad (FILEFLOP_SHOT_PADS=1): ten of them, so the list has its filter, the
/// first with Markdown, check lines and a long line. Made one after another, so the first is the newest.
fn sample_pads() -> Result<(), String> {
    let pads: [(&str, &str); 10] = [
        ("Garden plan", "Seeds to sow, and when.\n"),
        ("Book list", "- The long walk\n- A year of soups\n- Rivers and roads\n"),
        ("Quotes", "Plans are nothing; planning is everything.\n"),
        ("Recipes to try", "Lentil soup, flatbread, plum cake.\n"),
        ("Packing for the trip", "- [x] Tickets\n- [ ] Charger\n- [ ] Rain coat\n"),
        ("Ideas", "A shelf for the hall. A bigger desk lamp.\n"),
        ("Phone call notes", "Ask about the delivery date.\n"),
        ("Week plan", "Monday: tidy the shed. Tuesday: library.\n"),
        ("Shopping list", "- [ ] Oat milk\n- [x] Eggs\n- [ ] Bread\n- [ ] Apples\n"),
        (
            "Meeting notes",
            "# Meeting notes\n\nWith alice and the team, about the **new shelves** for the office.\n\n## To do\n\n- [x] Measure the wall\n- [ ] Ask for two offers\n- [ ] Pick a colour\n\nThis line is long on purpose, so that it shows what happens when a line is longer than the pad is wide: with wrapping on it goes on over several rows, and with wrapping off the text scrolls sideways.\n\n> Decided: oak, not pine.\n",
        ),
    ];
    for (title, text) in pads {
        let body = serde_json::to_string(&fileflop_shared::pad::PadNew { title: title.into(), text: text.into() }).map_err(|e| e.to_string())?;
        let made: fileflop_shared::pad::PadInfo = match net::fetch_now("POST", "/api/pad/new", Body::Json(body))? {
            (200..=299, bytes) => serde_json::from_slice(&bytes).map_err(|e| e.to_string())?,
            (status, bytes) => return Err(format!("The server refused a pad ({status}): {}", String::from_utf8_lossy(&bytes).trim())),
        };
        // Two are pinned: the newest, and an older one that shows above newer ones.
        if title == "Packing for the trip" || title == "Meeting notes" {
            ask("/api/pad/pin", &fileflop_shared::pad::PadPin { pad: made.id, pinned: true })?;
        }
        // (A second apart, so they are listed in this order.)
        std::thread::sleep(Duration::from_millis(1100));
    }
    Ok(())
}

/// A few made-up people for the control panel's table: some signed in once, one past their last day,
/// one switched off. Signing them in changes the session, so the admin signs in again afterwards.
fn sample_people(picture: &Picture) -> Result<(), String> {
    use fileflop_shared::api::AdminOp;
    let password = format!("{}-sample", picture.password);
    let people = [
        ("alice", "Alice Example", "alice@example.com", "Example Ltd", "Looks after the shared sections.", "", true, true),
        ("casey", "Casey Lane", "casey@example.org", "Sample Works", "", "2027-06-30", false, true),
        ("jordan", "Jordan Park", "jordan@example.net", "Example Ltd", "Left in the spring.", "2026-04-30", false, false),
        ("morgan", "", "", "", "", "", false, false),
        ("taylor", "Taylor Stone", "taylor@example.com", "", "", "", false, true),
    ];
    for (name, display, _, _, _, _, admin, _) in people {
        ask("/api/admin", &AdminOp::AddPerson { maintainer: name == "casey", name: name.into(), display: display.into(), password: password.clone(), admin })?;
    }
    for (name, _, _, _, _, _, _, signs_in) in people {
        if signs_in {
            ask("/api/sign-in", &serde_json::json!({ "name": name, "password": password }))?;
        }
    }
    ask("/api/sign-in", &serde_json::json!({ "name": picture.name, "password": picture.password }))?;
    let view: fileflop_shared::api::AdminView = match net::fetch_now("GET", "/api/admin", Body::Empty)? {
        (200, bytes) => serde_json::from_slice(&bytes).map_err(|e| e.to_string())?,
        (status, _) => return Err(format!("The server refused the list of people ({status})")),
    };
    for (name, display, email, company, note, ends_on, _, _) in people {
        let Some(u) = view.users.iter().find(|u| u.name == name) else { continue };
        ask("/api/admin", &AdminOp::SetDetails { id: u.id.clone(), display: display.into(), email: email.into(), company: company.into(), note: note.into(), ends_on: ends_on.into() })?;
        if name == "morgan" {
            ask("/api/admin", &AdminOp::SetDisabled { id: u.id.clone(), disabled: true })?;
        }
    }
    Ok(())
}

/// FILEFLOP_SHOT_WAITING=1: others may ask for access, two made-up people of the directory (the server's
/// made-up directory: picture.rs there) wait for approval, and a third was refused.
fn sample_waiting(picture: &Picture) -> Result<(), String> {
    use fileflop_shared::api::AdminOp;
    let groups = "cn=fileflop-users,ou=groups,dc=example,dc=com";
    ask("/api/admin", &AdminOp::SaveAccess { users: Vec::new(), provider_groups: String::new(), directory_groups: groups.into(), approval: Some(true) })?;
    for name in ["drew@example.net", "blake@example.com", "quinn@example.org"] {
        // (Each is told to wait: 401, and no session.)
        net::fetch_now("POST", "/api/sign-in", Body::Json(serde_json::json!({ "name": name, "password": "made-up password" }).to_string()))?;
        std::thread::sleep(Duration::from_millis(1100));
    }
    ask("/api/sign-in", &serde_json::json!({ "name": picture.name, "password": picture.password }))?;
    let id = person_id("drew@example.net")?;
    ask("/api/admin", &AdminOp::Refuse { id })
}

/// Made-up mail settings (with a made-up password) and an address for the admin. The picture's server
/// never sends a mail, whatever is set; its mail log shows made-up lines.
fn sample_mail(picture: &Picture) -> Result<(), String> {
    use fileflop_shared::api::{AdminOp, MailSecurity, MailSettings};
    let id = person_id(&picture.name)?;
    ask("/api/admin", &AdminOp::SetDetails { id, display: String::new(), email: format!("{}@example.com", picture.name), company: String::new(), note: String::new(), ends_on: String::new() })?;
    let settings = MailSettings {
        enabled: true,
        host: "mail.example.com".into(),
        port: 587,
        security: MailSecurity::StartTls,
        user: "fileflop@example.com".into(),
        password: Some(format!("{}-mail", picture.password)),
        from_address: "fileflop@example.com".into(),
        from_name: "Fileflop".into(),
        public_url: String::new(),
    };
    ask("/api/admin", &AdminOp::SaveMail(settings))
}

/// Made-up comments: the admin's on two things of their own, riley's on a file of "Documents", which the
/// admin shares with riley (look only). The admin is signed in again afterwards.
fn sample_comments(picture: &Picture, password: &str, add_riley: bool) -> Result<(), String> {
    use fileflop_shared::api::{AdminOp, RootKind, ShareOp, State};
    use fileflop_shared::comments::{CommentOp, CommentRequest};
    if add_riley {
        ask("/api/admin", &AdminOp::AddPerson { maintainer: false, name: "riley".into(), display: "Riley".into(), password: password.into(), admin: false })?;
    }
    ask("/api/share", &ShareOp::Give { path: "/Documents".into(), to: vec!["riley".into()], writable: false, groups: Vec::new() })?;
    let root_of = |kind: RootKind| -> Result<String, String> {
        let state: State = match net::fetch_now("GET", "/api/state", Body::Empty)? {
            (200, bytes) => serde_json::from_slice(&bytes).map_err(|e| e.to_string())?,
            (status, _) => return Err(format!("The server refused its state ({status})")),
        };
        state.roots.into_iter().find(|r| r.kind == kind).map(|r| r.id).ok_or_else(|| "a place for the comments is missing".to_string())
    };
    let say = |root: &str, path: &str, text: &str| ask("/api/comment", &CommentRequest { root: root.into(), path: path.into(), op: CommentOp::Add { text: text.into() } });
    let home = root_of(RootKind::Home)?;
    say(&home, "/Welcome to Fileflop.md", "Read this first, then keep it or throw it away.")?;
    say(&home, "/Welcome to Fileflop.md", "The part about the trash is worth knowing.")?;
    say(&home, "/Documents", "The spring catalogue goes in here once it is ready.")?;
    say(&home, "/", "Tidy up before the end of the month.")?;
    ask("/api/sign-in", &serde_json::json!({ "name": "riley", "password": password }))?;
    let shared = root_of(RootKind::Shared)?;
    say(&shared, "/Meeting notes.md", "I can bring the budget sheet on Monday.")?;
    say(&shared, "/Meeting notes.md", "Five photos for the website are picked: the sunset, the dunes and three of the city at dusk. Tell me if you would rather have the sea.")?;
    ask("/api/sign-in", &serde_json::json!({ "name": picture.name, "password": picture.password }))?;
    say(&home, "/Documents/Meeting notes.md", "Thanks, that helps. The sea can wait for the summer page.")?;
    Ok(())
}

/// FILEFLOP_SHOT_STORAGE=earlier: riley adds an FTP server of their own (at a made-up address) while members
/// may, and the admin then switches that off (`switch_off`; =own: it stays on).
fn sample_own_storage(picture: &Picture, password: &str, switch_off: bool) -> Result<(), String> {
    use fileflop_shared::api::{AdminOp, MountKind, NewMount};
    ask("/api/sign-in", &serde_json::json!({ "name": "riley", "password": password }))?;
    let ftp = NewMount { name: "Riley's FTP".into(), kind: MountKind::Ftp, folder: String::new(), nfs_source: String::new(), ftp_host: "192.0.2.10".into(), ftp_port: String::new(), ftp_user: "riley".into(), ftp_password: "made-up".into(), ftp_dir: String::new(), s3: Default::default(), smb: Default::default(), encrypt: false, writable: true, everyone: false, for_groups: false, groups: Vec::new() };
    ask("/api/admin", &AdminOp::AddMount(ftp))?;
    ask("/api/sign-in", &serde_json::json!({ "name": picture.name, "password": picture.password }))?;
    if !switch_off {
        return Ok(());
    }
    ask("/api/admin", &AdminOp::SetMembersAddStorage { on: false })
}

/// Made-up keys for other programs: two of the admin's, and on a page of the control panel one each of
/// alice and taylor (made up there). The keys themselves are dropped at once; the box of a new key shows a
/// made-up one (FILEFLOP_SHOT_KEYS=shown).
fn sample_keys(picture: &Picture) -> Result<(), String> {
    use fileflop_shared::api::KeyOp;
    let make = |name: &str, change: bool, last_day: &str| ask("/api/keys", &KeyOp::Make { name: name.into(), change, last_day: last_day.into(), limit: None });
    make("Backup script", true, "")?;
    make("Calendar sync", false, "2027-06-30")?;
    // (An agent's key: the Scratchpad and one folder of the admin's own files.)
    let state: fileflop_shared::api::State = match net::fetch_now("GET", "/api/state", Body::Empty)? {
        (200, bytes) => serde_json::from_slice(&bytes).map_err(|e| e.to_string())?,
        (status, _) => return Err(format!("The server refused its state ({status})")),
    };
    if let Some(home) = state.roots.iter().find(|r| r.kind == fileflop_shared::api::RootKind::Home) {
        let places = vec![fileflop_shared::api::KeyPlace { root: home.id.clone(), name: String::new(), path: "/Projects".into(), change: Some(true) }];
        ask("/api/keys", &KeyOp::Make { name: "Claude Code".into(), change: false, last_day: String::new(), limit: Some(fileflop_shared::api::KeyLimit { pads: true, pads_change: Some(false), places }) })?;
    }
    if std::env::var("FILEFLOP_SHOT_PLACE").is_ok_and(|p| p.starts_with("panel")) {
        let password = format!("{}-sample", picture.password);
        for (person, key, change) in [("alice", "Photo frame", false), ("taylor", "Nightly copy", true)] {
            ask("/api/sign-in", &serde_json::json!({ "name": person, "password": password }))?;
            make(key, change, "")?;
        }
        ask("/api/sign-in", &serde_json::json!({ "name": picture.name, "password": picture.password }))?;
    }
    Ok(())
}

/// FILEFLOP_SHOT_SIGN_IN_ROWS: `n` made-up groups of each kind and people who may sign in (the groups the
/// environment's, `given`, as the server's picture.rs sets them then).
fn made_up_sign_in_rows(n: usize, given: bool) -> fileflop_shared::api::AdminOp {
    let first = ["alice", "bob@example.com", "casey", "drew", "emery", "finley"];
    let users = (0..n).map(|i| first.get(i).map(|s| s.to_string()).unwrap_or_else(|| format!("person{:03}", i + 1))).collect();
    let (provider_groups, directory_groups) = if given {
        ("staff, design".to_string(), "cn=staff,ou=groups,dc=example,dc=com;cn=design,ou=groups,dc=example,dc=com".to_string())
    } else {
        let names = ["staff", "design", "ops"];
        let name = |i: usize| names.get(i).map(|s| s.to_string()).unwrap_or_else(|| format!("team-{:03}", i + 1));
        let oidc: Vec<String> = (0..n).map(name).collect();
        // (The second DN long, to see it cut in its middle.)
        let dn = |i: usize| if i == 1 { "cn=design-and-marketing-review-board,ou=committees,ou=northern-region,ou=groups,dc=example,dc=com".to_string() } else { format!("cn={},ou=groups,dc=example,dc=com", name(i)) };
        (oidc.join(", "), (0..n).map(dn).collect::<Vec<_>>().join(";"))
    };
    fileflop_shared::api::AdminOp::SaveAccess { users, provider_groups, directory_groups, approval: None }
}

/// Plan 022's made-up things: sharing links, a name and a picture, features switched off.
fn sample_control_panel() -> Result<(), String> {
    use fileflop_shared::api::{AdminOp, Features, Op, OpRequest, RootKind, State};
    if std::env::var("FILEFLOP_SHOT_LINKS").is_ok() {
        let state: State = match net::fetch_now("GET", "/api/state", Body::Empty)? {
            (200, bytes) => serde_json::from_slice(&bytes).map_err(|e| e.to_string())?,
            (status, _) => return Err(format!("The server refused its state ({status})")),
        };
        let home = state.roots.into_iter().find(|r| r.kind == RootKind::Home).map(|r| r.id).ok_or("the admin has no home")?;
        for (path, days) in [("/Photos/Sea morning.jpg", Some(7)), ("/Projects/Website", None)] {
            ask("/api/op", &OpRequest { root: home.clone(), op: Op::Link { path: path.into(), days } })?;
        }
    }
    if std::env::var("FILEFLOP_SHOT_LOOKS").is_ok() {
        ask("/api/admin", &AdminOp::SetLooks { name: "Team files".into(), theme: String::new() })?;
        // A made-up picture: a round blue-green mark.
        let img = image::RgbaImage::from_fn(96, 96, |x, y| {
            let (dx, dy) = (x as f32 - 47.5, y as f32 - 47.5);
            if dx * dx + dy * dy < 46.0 * 46.0 { image::Rgba([30, (120 + x) as u8, (200 - y) as u8, 255]) } else { image::Rgba([0, 0, 0, 0]) }
        });
        let mut bytes = Vec::new();
        img.write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Png).map_err(|e| e.to_string())?;
        ask("/api/admin", &AdminOp::SetPicture { bytes })?;
    }
    // A tab icon chosen (after the made-up picture, so "logo" can be).
    if let Ok(icon) = std::env::var("FILEFLOP_SHOT_TAB_ICON") {
        ask("/api/admin", &AdminOp::SetTabIcon { icon })?;
    }
    if std::env::var("FILEFLOP_SHOT_FEATURES").as_deref() == Ok("off") {
        ask("/api/admin", &AdminOp::SetFeatures(Features { sharing: false, pads: false, comments: false, folder_uploads: false, editing: false, updates: false, addresses: false, agent_documents: false }))?;
    }
    Ok(())
}

/// A made-up file put in through Fileflop, so "Created by" and "Changed by" name someone.
fn sample_made_here() -> Result<(), String> {
    use fileflop_shared::api::{RootKind, State};
    let state: State = match net::fetch_now("GET", "/api/state", Body::Empty)? {
        (200, bytes) => serde_json::from_slice(&bytes).map_err(|e| e.to_string())?,
        (status, _) => return Err(format!("The server refused its state ({status})")),
    };
    let home = state.roots.into_iter().find(|r| r.kind == RootKind::Home).map(|r| r.id).ok_or("the admin has no home")?;
    let url = net::url("/api/upload", &[("root", &home), ("dir", "/"), ("name", "Garden plan.txt")]);
    match net::fetch_now("POST", &url, Body::Json("Beans in the north bed, tomatoes in the south.\n".into()))? {
        (200..=299, _) => Ok(()),
        (status, bytes) => Err(format!("The server refused the file ({status}): {}", String::from_utf8_lossy(&bytes).trim())),
    }
}

/// FILEFLOP_SHOT_AS_PDF=on|ready|making|big|slow|failed: the page is told LibreOffice is there and on (the
/// picture's server has none); with a state, the file looked at has that state of its PDF of all pages
/// (`as_pdf.rs`), as the server would answer. Told again every frame, over what the server says.
fn shot_as_pdf(app: &mut crate::app::FileflopApp, how: &str) {
    use crate::as_pdf::Made;
    if let Some(s) = app.state.as_mut() {
        for h in s.helpers.iter_mut().filter(|h| h.key == "soffice") {
            h.found = true;
        }
        s.server.helpers.insert("soffice".into(), true);
        // (DeckCraft as the image has it, with what the server lists for it once LibreOffice is there.)
        for e in s.editors.iter_mut().filter(|e| e.folder == "deckcraft") {
            e.found = true;
            if !e.endings.iter().any(|x| x == "odp") {
                e.endings.push("odp".into());
            }
        }
    }
    let made = match how {
        "ready" => Made::Ready,
        "making" => Made::Asking,
        "big" | "slow" | "failed" => Made::Failed(how.into()),
        _ => return,
    };
    if let Some(v) = &app.viewer {
        app.as_pdf = Some((v.entry.path.clone(), made));
    }
}

/// A made-up Keynote file: a zip holding only the picture Apple's files carry of their first page
/// ("preview.jpg", a slide drawn here), which is what Fileflop shows of it without LibreOffice.
fn made_up_keynote() -> Vec<u8> {
    let (w, h) = (800u32, 600u32);
    let slide = image::RgbImage::from_fn(w, h, |x, y| {
        let band = y < 120;
        let block = (80..720).contains(&x) && ((200..230).contains(&y) || (270..300).contains(&y) || (340..370).contains(&y)) && x < 720 - (y % 3) * 60;
        if band {
            image::Rgb([38, 70, 140])
        } else if block {
            image::Rgb([200, 206, 218])
        } else {
            image::Rgb([250, 250, 252])
        }
    });
    let mut jpeg = Vec::new();
    let _ = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 85).encode_image(&slide);
    stored_zip(&[("preview.jpg", &jpeg), ("Index/Document.iwa", b"\0")])
}

/// A zip file of these files, stored as they are.
fn stored_zip(files: &[(&str, &[u8])]) -> Vec<u8> {
    fn crc32(bytes: &[u8]) -> u32 {
        let mut c = 0xffff_ffffu32;
        for b in bytes {
            c ^= *b as u32;
            for _ in 0..8 {
                c = if c & 1 == 1 { (c >> 1) ^ 0xedb8_8320 } else { c >> 1 };
            }
        }
        !c
    }
    let (mut out, mut central) = (Vec::new(), Vec::new());
    for (name, bytes) in files {
        let (crc, size, at) = (crc32(bytes), bytes.len() as u32, out.len() as u32);
        let head = |sig: u32, central: bool| {
            let mut v = sig.to_le_bytes().to_vec();
            if central {
                v.extend(20u16.to_le_bytes());
            }
            v.extend(20u16.to_le_bytes());
            v.extend([0u8; 6]); // flags, method (stored), time
            v.extend(0x21u16.to_le_bytes()); // date
            v.extend(crc.to_le_bytes());
            v.extend(size.to_le_bytes());
            v.extend(size.to_le_bytes());
            v.extend((name.len() as u16).to_le_bytes());
            v.extend(0u16.to_le_bytes());
            if central {
                v.extend([0u8; 10]); // comment, disk, attributes
                v.extend(at.to_le_bytes());
            }
            v.extend(name.as_bytes());
            v
        };
        out.extend(head(0x0403_4b50, false));
        out.extend_from_slice(bytes);
        central.extend(head(0x0201_4b50, true));
    }
    let (at, len) = (out.len() as u32, central.len() as u32);
    out.extend(central);
    out.extend(0x0605_4b50u32.to_le_bytes());
    out.extend([0u8; 4]);
    out.extend((files.len() as u16).to_le_bytes());
    out.extend((files.len() as u16).to_le_bytes());
    out.extend(len.to_le_bytes());
    out.extend(at.to_le_bytes());
    out.extend(0u16.to_le_bytes());
    out
}

/// Made-up text files in "Notes", for the viewer and the text editor.
fn sample_texts() -> Result<(), String> {
    use fileflop_shared::api::{RootKind, State};
    let state: State = match net::fetch_now("GET", "/api/state", Body::Empty)? {
        (200, bytes) => serde_json::from_slice(&bytes).map_err(|e| e.to_string())?,
        (status, _) => return Err(format!("The server refused its state ({status})")),
    };
    let home = state.roots.into_iter().find(|r| r.kind == RootKind::Home).map(|r| r.id).ok_or("the admin has no home")?;
    let md = "# Garden plan\n\nA plan for the **spring beds**, with *notes* from the last ~~two~~ three seasons. \
Seeds come from [the seed shop](https://example.com/seeds); questions go to [alice](mailto:alice@example.com). \
Use `rake --light` before sowing.\n\n## This week\n\n- [x] Order seeds\n- [x] Clean the shed\n- [ ] Dig the north bed\n  \
- Compost first\n  - Then the edging\n- [ ] Plant the beans\n\n## Beds\n\n| Bed | Plant | Rows | Sun |\n|:----|:------|-----:|:---:|\n\
| North | Beans | 4 | half |\n| South | Tomatoes | 6 | full |\n| East | Lettuce and spinach, mixed | 12 | shade |\n\n\
> Water early in the morning, never at noon.\n> The soil keeps it longer.\n\n### Steps\n\n1. Loosen the soil\n2. Add compost\n3. Sow in rows\n\n\
```rust\nfn rows(bed_cm: u32, gap_cm: u32) -> u32 {\n    // One row every gap, none at the edge.\n    bed_cm / gap_cm - 1\n}\n```\n\n\
<div class=\"note\">HTML stays as text.</div>\n\n---\n\n![Dunes in the evening](../Photos/Dunes.jpg)\n";
    let files: [(&str, &str); 4] = [
        ("Markdown sample.md", md),
        ("settings.json", "{\"name\":\"Garden\",\"beds\":[{\"bed\":\"North\",\"rows\":4,\"sun\":0.5},{\"bed\":\"South\",\"rows\":6,\"sun\":1.0}],\"water\":{\"early\":true,\"litres\":12.50},\"notes\":null}"),
        ("broken.json", "{\n  \"name\": \"Garden\",\n  \"beds\": [\"North\", \"South\"]\n  \"water\": true\n}\n"),
        ("feed.xml", "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<!-- made-up news -->\n<feed lang=\"en\"><title>Garden news</title><entry id=\"1\"><title>Beans are up</title><link href=\"https://example.com/beans\"/><summary>The <b>north</b> bed is green &amp; growing.</summary></entry><entry id=\"2\"><title>Rain on Friday</title></entry></feed>\n"),
    ];
    let mut files: Vec<(&str, String)> = files.iter().map(|(n, t)| (*n, t.to_string())).collect();
    // (Plan 056: a table of values and a tree.)
    files.extend(more_samples());
    if std::env::var("FILEFLOP_SHOT_BIG").is_ok() {
        let big_md: String = (0..2500).map(|i| format!("## Part {i}\n\nSome **words** and `code` in part {i}, with [a link](https://example.com/{i}).\n\n- one\n- two\n\n| a | b |\n|---|---|\n| {i} | x |\n\n")).collect();
        let big_json = format!("[{}]", (0..16000).map(|i| format!("{{\"id\":{i},\"name\":\"Item number {i}\",\"ok\":true,\"size\":{}.5}}", i * 3)).collect::<Vec<_>>().join(","));
        files.push(("big.md", big_md));
        files.push(("big.json", big_json));
    }
    for (name, text) in files {
        let url = net::url("/api/upload", &[("root", &home), ("dir", "/"), ("name", name), ("sub", "Notes")]);
        match net::fetch_now("POST", &url, Body::Json(text))? {
            (200..=299, _) => {}
            (status, bytes) => return Err(format!("The server refused {name} ({status}): {}", String::from_utf8_lossy(&bytes).trim())),
        }
    }
    // (And a made-up Keynote file, for the viewer of a file shown in full as a PDF.)
    let url = net::url("/api/upload", &[("root", &home), ("dir", "/"), ("name", "Spring talk.key"), ("sub", "Notes")]);
    match net::send_bytes_now(&url, &made_up_keynote())? {
        200..=299 => {}
        status => return Err(format!("The server refused the Keynote file ({status})")),
    }
    Ok(())
}

/// Made-up files for the table, the tree and the mail of the viewer (plan 056).
fn more_samples() -> Vec<(&'static str, String)> {
    let plants = ["Beans", "Tomatoes", "Lettuce", "Spinach", "Carrots", "Onions", "Peas", "Kale", "Leeks", "Radishes"];
    let beds = ["North", "South", "East", "West"];
    let mut csv = String::from("Bed,Plant,Rows,Kilos,Sown,Note\n");
    for i in 0..40usize {
        let note = match i % 7 {
            0 => "\"Water early, never at noon\"",
            3 => "\"Netting, against birds\"",
            5 => "Mulch",
            _ => "",
        };
        csv.push_str(&format!("{},{},{},{}.{},2026-03-{:02},{}\n", beds[i % 4], plants[(i * 3) % 10], 2 + i % 9, 3 + (i * 7) % 40, i % 10, 1 + i % 28, note));
    }
    let yaml = "# made-up settings\nname: Garden\nseason: 2026\nbeds:\n  - name: North\n    rows: 4\n    sun: half\n  - name: South\n    rows: 6\n    sun: full\nwater:\n  early: true\n  litres: 12.5\n  days: [mon, wed, fri]\nnotes: null\n".to_string();
    let eml = "From: =?utf-8?Q?Alice_M=C3=BCller?= <alice@example.com>\r\nTo: Bob <bob@example.com>\r\nCc: carol@example.com\r\nDate: Thu, 17 Dec 2026 09:12:00 +0100\r\nSubject: =?utf-8?B?UGxhbnMgZsO8ciBkZW4gR2FydGVu?=\r\nMIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=\"b1\"\r\n\r\n--b1\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Transfer-Encoding: quoted-printable\r\n\r\nHi Bob,\r\n\r\nthe beds are ready. The plan for the spring is attached, with the list of=\r\n seeds to order.\r\n\r\nWater early in the morning, never at noon.\r\n\r\nAlice\r\n--b1\r\nContent-Type: application/pdf; name=\"Spring plan.pdf\"\r\nContent-Disposition: attachment; filename=\"Spring plan.pdf\"\r\nContent-Transfer-Encoding: base64\r\n\r\nJVBERi0xLjQKJSBtYWRlLXVwCg==\r\n--b1\r\nContent-Type: text/csv; name=\"Seeds.csv\"\r\nContent-Disposition: attachment; filename=\"Seeds.csv\"\r\n\r\nPlant,Packets\r\nBeans,4\r\nPeas,2\r\n--b1--\r\n".to_string();
    // A tar file of text files: headers and text are all ASCII, so it goes up as text.
    let tar_entry = |name: &str, kind: u8, data: &str| -> Vec<u8> {
        let mut h = [0u8; 512];
        h[..name.len()].copy_from_slice(name.as_bytes());
        h[100..107].copy_from_slice(b"0000644");
        h[124..135].copy_from_slice(format!("{:011o}", data.len()).as_bytes());
        h[136..147].copy_from_slice(b"15100000000");
        h[156] = kind;
        h[257..263].copy_from_slice(b"ustar\0");
        h[263..265].copy_from_slice(b"00");
        h[148..156].copy_from_slice(b"        ");
        let sum: u32 = h.iter().map(|&b| b as u32).sum();
        h[148..155].copy_from_slice(format!("{sum:06o}\0").as_bytes());
        let mut out = h.to_vec();
        out.extend_from_slice(data.as_bytes());
        out.resize(out.len() + (512 - data.len() % 512) % 512, 0);
        out
    };
    let mut tar = Vec::new();
    for (name, kind, data) in [("Garden/", b'5', ""), ("Garden/Beds/", b'5', ""), ("Garden/Beds/North.txt", b'0', "Beans, four rows.\n"), ("Garden/Beds/South.txt", b'0', "Tomatoes, six rows.\n"), ("Garden/Seeds.csv", b'0', "Plant,Packets\nBeans,4\nPeas,2\n"), ("Garden/README.md", b'0', "# Garden\n\nPlans for the spring.\n")] {
        tar.extend(tar_entry(name, kind, data));
    }
    tar.extend_from_slice(&[0u8; 1024]);
    let tar = String::from_utf8(tar).unwrap_or_default();
    vec![("Harvest.csv", csv), ("garden.yaml", yaml), ("Garden plans.eml", eml), ("Garden.tar", tar)]
}

/// FILEFLOP_SHOT_PROGRAMS: made-up programs, an installer, a disk image and files of no known kind, in
/// "Installers" (plan 035: how each opens).
fn sample_programs() -> Result<(), String> {
    use fileflop_shared::api::{RootKind, State};
    let state: State = match net::fetch_now("GET", "/api/state", Body::Empty)? {
        (200, bytes) => serde_json::from_slice(&bytes).map_err(|e| e.to_string())?,
        (status, _) => return Err(format!("The server refused its state ({status})")),
    };
    let home = state.roots.into_iter().find(|r| r.kind == RootKind::Home).map(|r| r.id).ok_or("the admin has no home")?;
    let files: [(&str, &str); 6] = [
        ("Garden planner setup.exe", "MZ\u{0}\u{0} made-up program"),
        ("Garden planner.msi", "\u{0}made-up installer"),
        ("Garden planner.dmg", "\u{0}made-up disk image"),
        ("Makefile", "all:\n\tcargo build\n"),
        ("seeds.dat", "\u{0}\u{1}made-up data"),
        ("Planting guide.docx", "made-up document"),
    ];
    for (name, text) in files {
        let url = net::url("/api/upload", &[("root", &home), ("dir", "/"), ("name", name), ("sub", "Installers")]);
        match net::fetch_now("POST", &url, Body::Json(text.to_string()))? {
            (200..=299, _) => {}
            (status, bytes) => return Err(format!("The server refused {name} ({status}): {}", String::from_utf8_lossy(&bytes).trim())),
        }
    }
    Ok(())
}

/// FILEFLOP_SHOT_MEDIA: made-up video and sound files in "Media" (plan 055: the sound player's surroundings, and
/// with =cant the card of a file the browser can't play; the player itself is the browser's and isn't drawn).
fn sample_media() -> Result<(), String> {
    use fileflop_shared::api::{RootKind, State};
    let state: State = match net::fetch_now("GET", "/api/state", Body::Empty)? {
        (200, bytes) => serde_json::from_slice(&bytes).map_err(|e| e.to_string())?,
        (status, _) => return Err(format!("The server refused its state ({status})")),
    };
    let home = state.roots.into_iter().find(|r| r.kind == RootKind::Home).map(|r| r.id).ok_or("the admin has no home")?;
    for name in ["Evening walk.mkv", "Evening walk.srt", "Morning song.mp3", "Night song.flac", "Harbour.mp4"] {
        let url = net::url("/api/upload", &[("root", &home), ("dir", "/"), ("name", name), ("sub", "Media")]);
        match net::fetch_now("POST", &url, Body::Json("made-up sound and pictures".to_string()))? {
            (200..=299, _) => {}
            (status, bytes) => return Err(format!("The server refused {name} ({status}): {}", String::from_utf8_lossy(&bytes).trim())),
        }
    }
    Ok(())
}

/// FILEFLOP_SHOT_STARRED: a section "Team" with made-up files, some starred (and with `away`, a section
/// "Archive" with a star, whose folder is taken away afterwards).
fn sample_starred(picture: &Picture, away: bool) -> Result<(), String> {
    use fileflop_shared::api::{AdminOp, Op, OpRequest, State};
    let mut made = vec![("Team", vec![("Builds/app-1.0.zip", "made-up build"), ("Builds/app-1.1.zip", "made-up build, newer"), ("Release notes.md", "# 1.1\n\n- Faster start\n- Fewer clicks\n"), ("Budget 2027.csv", "item,amount\nservers,1200\n")], vec!["Builds", "Builds/app-1.1.zip", "Release notes.md"])];
    if away {
        made.push(("Archive", vec![("Old plan.txt", "made-up plan")], vec!["Old plan.txt"]));
    }
    for (name, files, _) in &made {
        let folder = picture.sections.join(name);
        for (f, text) in files {
            let path = folder.join(f);
            std::fs::create_dir_all(path.parent().unwrap_or(&folder)).map_err(|e| e.to_string())?;
            std::fs::write(&path, text).map_err(|e| e.to_string())?;
        }
        ask("/api/admin", &AdminOp::AddSection { name: name.to_string(), folder: folder.to_string_lossy().to_string(), writable: true, everyone: true, groups: Vec::new() })?;
    }
    let state: State = match net::fetch_now("GET", "/api/state", Body::Empty)? {
        (200, bytes) => serde_json::from_slice(&bytes).map_err(|e| e.to_string())?,
        (status, _) => return Err(format!("The server refused its state ({status})")),
    };
    for (name, _, stars) in &made {
        let root = state.roots.iter().find(|r| r.name == *name).map(|r| r.id.clone()).ok_or_else(|| format!("{name} isn't there"))?;
        let mut meta: fileflop_shared::meta::Meta = match net::fetch_now("GET", &net::url("/api/meta", &[("root", &root)]), Body::Empty)? {
            (200, bytes) => serde_json::from_slice(&bytes).map_err(|e| e.to_string())?,
            (status, _) => return Err(format!("The server refused the notes of {name} ({status})")),
        };
        meta.stars.extend(stars.iter().map(|s| s.to_string()));
        ask("/api/op", &OpRequest { root, op: Op::Notes { meta } })?;
    }
    if away {
        let folder = picture.sections.join("Archive");
        std::fs::rename(&folder, folder.with_file_name("Archive-away")).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// The id of a person, as the admin's view has it.
fn person_id(name: &str) -> Result<String, String> {
    let view: fileflop_shared::api::AdminView = match net::fetch_now("GET", "/api/admin", Body::Empty)? {
        (200, bytes) => serde_json::from_slice(&bytes).map_err(|e| e.to_string())?,
        (status, _) => return Err(format!("The server refused the list of people ({status})")),
    };
    view.users.iter().find(|u| u.name == name).map(|u| u.id.clone()).ok_or_else(|| format!("{name} isn't there"))
}

/// FILEFLOP_SHOT_HOMES=nowhere: no place is for everyone any more (only for groups), and riley is in no group.
fn sample_nowhere() -> Result<(), String> {
    use fileflop_shared::api::{AdminOp, AdminView};
    let view: AdminView = match net::fetch_now("GET", "/api/admin", Body::Empty)? {
        (200, bytes) => serde_json::from_slice(&bytes).map_err(|e| e.to_string())?,
        (status, _) => return Err(format!("The server refused the admin's view ({status})")),
    };
    for s in view.sections.iter().filter(|s| s.everyone) {
        ask("/api/admin", &AdminOp::SetSectionAccess { id: s.id.clone(), everyone: false, groups: Vec::new() })?;
    }
    for m in view.mounts.iter().filter(|m| m.everyone) {
        ask("/api/admin", &AdminOp::SetMountAccess { id: m.id.clone(), everyone: false, groups: Vec::new() })?;
    }
    let riley = view.users.iter().find(|u| u.name == "riley").map(|u| u.id.clone()).unwrap_or_default();
    for g in &view.groups {
        ask("/api/admin", &AdminOp::SetMembers { id: g.id.clone(), members: g.members.iter().filter(|m| **m != riley).cloned().collect() })?;
    }
    Ok(())
}

/// FILEFLOP_SHOT_ORDER=1: an order of the side list of the person drawn: their places, the fixed rows and their
/// collections each turned around.
fn sample_order() -> Result<Vec<String>, String> {
    use fileflop_shared::api::{RootKind, State};
    use fileflop_shared::order::*;
    let state: State = match net::fetch_now("GET", "/api/state", Body::Empty)? {
        (200, bytes) => serde_json::from_slice(&bytes).map_err(|e| e.to_string())?,
        (status, _) => return Err(format!("The server refused its state ({status})")),
    };
    let collections: Vec<fileflop_shared::collections::CollectionView> = match net::fetch_now("GET", "/api/collections", Body::Empty)? {
        (200, bytes) => serde_json::from_slice(&bytes).map_err(|e| e.to_string())?,
        _ => Vec::new(),
    };
    let mut order: Vec<String> = state.roots.iter().filter(|r| r.kind != RootKind::Shared).map(|r| r.id.clone()).chain(state.remotes.iter().map(|m| m.id.clone())).collect();
    order.reverse();
    order.extend([TRASH, STARRED, PHOTOS, RECENT, SHARED].map(String::from));
    order.extend(collections.into_iter().rev().map(|c| c.id));
    Ok(order)
}

/// Two made-up groups (one filled at sign-in, one with rights switched off), a section only for one of
/// them and one for everyone, a mount of a folder for the groups, and an FTP server, an S3 bucket and an SMB
/// share for everyone (made-up addresses: nothing is asked there until one is opened); with
/// `share`, "Projects" is shared with a group too.
fn sample_groups(picture: &Picture, share: bool) -> Result<(), String> {
    use fileflop_shared::api::{AdminOp, Rights, SectionGroup, ShareOp};
    ask("/api/admin", &AdminOp::AddGroup { name: "Designers".into() })?;
    ask("/api/admin", &AdminOp::AddGroup { name: "Staff".into() })?;
    let view: fileflop_shared::api::AdminView = match net::fetch_now("GET", "/api/admin", Body::Empty)? {
        (200, bytes) => serde_json::from_slice(&bytes).map_err(|e| e.to_string())?,
        (status, _) => return Err(format!("The server refused the admin's view ({status})")),
    };
    let id_of = |name: &str| view.groups.iter().find(|g| g.name == name).map(|g| g.id.clone()).unwrap_or_default();
    let (designers, staff) = (id_of("Designers"), id_of("Staff"));
    let ids = |names: &[&str]| -> Vec<String> { view.users.iter().filter(|u| names.contains(&u.name.as_str())).map(|u| u.id.clone()).collect() };
    ask("/api/admin", &AdminOp::SetMembers { id: designers.clone(), members: ids(&["alice", "casey", "riley"]) })?;
    ask("/api/admin", &AdminOp::SetMembers { id: staff.clone(), members: ids(&["alice", "casey", "jordan", "taylor", "riley"]) })?;
    ask("/api/admin", &AdminOp::SetGroupDirectory { id: staff.clone(), directory: true })?;
    ask("/api/admin", &AdminOp::SetRights { id: designers.clone(), group: true, rights: Rights { pad: false, space_mb: 500, ..Rights::default() } })?;
    for (name, everyone, groups) in [("Design", false, vec![SectionGroup { id: designers.clone(), writable: true }, SectionGroup { id: staff.clone(), writable: false }]), ("Handbook", true, Vec::new())] {
        // (The Handbook in Fileflop's own storage: no folder sent, the server makes one.)
        let folder = if everyone {
            String::new()
        } else {
            let folder = picture.sections.join(name);
            std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
            folder.to_string_lossy().to_string()
        };
        ask("/api/admin", &AdminOp::AddSection { name: name.into(), folder, writable: false, everyone, groups })?;
    }
    let drawings = picture.sections.join("Drawings");
    std::fs::create_dir_all(&drawings).map_err(|e| e.to_string())?;
    let mount = |name: &str, kind: fileflop_shared::api::MountKind, folder: String, host: &str, everyone: bool, groups: Vec<SectionGroup>| fileflop_shared::api::NewMount {
        name: name.into(),
        kind,
        folder,
        nfs_source: String::new(),
        ftp_host: host.into(),
        ftp_port: String::new(),
        ftp_user: String::new(),
        ftp_password: String::new(),
        ftp_dir: String::new(),
        s3: Default::default(),
        smb: Default::default(),
        encrypt: false,
        writable: false,
        everyone,
        for_groups: !groups.is_empty(),
        groups,
    };
    let for_groups = vec![SectionGroup { id: designers.clone(), writable: false }, SectionGroup { id: staff.clone(), writable: true }];
    ask("/api/admin", &AdminOp::AddMount(mount("Drawings", fileflop_shared::api::MountKind::Folder, drawings.to_string_lossy().to_string(), "", false, for_groups)))?;
    ask("/api/admin", &AdminOp::AddMount(fileflop_shared::api::NewMount { ftp_user: "alice".into(), ftp_password: "made-up".into(), ftp_dir: "/pub".into(), ..mount("Old server", fileflop_shared::api::MountKind::Ftp, String::new(), "files.example.org", true, Vec::new()) }))?;
    let s3 = fileflop_shared::api::S3Form { endpoint: "https://s3.example.org".into(), bucket: "team-files".into(), prefix: "office".into(), access_key: "made-up".into(), secret_key: "made-up".into(), path_style: true, ..Default::default() };
    ask("/api/admin", &AdminOp::AddMount(fileflop_shared::api::NewMount { s3, encrypt: std::env::var("FILEFLOP_SHOT_SEALED").is_ok(), ..mount("Bucket", fileflop_shared::api::MountKind::S3, String::new(), "", true, Vec::new()) }))?;
    let smb = fileflop_shared::api::SmbForm { server: "files.example.org".into(), share: "team".into(), user: "alice".into(), password: "made-up".into(), ..Default::default() };
    ask("/api/admin", &AdminOp::AddMount(fileflop_shared::api::NewMount { smb, ..mount("Windows share", fileflop_shared::api::MountKind::Smb, String::new(), "", true, Vec::new()) }))?;
    if share {
        ask("/api/share", &ShareOp::Give { path: "/Projects".into(), to: Vec::new(), writable: false, groups: vec![designers] })?;
    }
    Ok(())
}

/// Made-up sets of fields and values (FILEFLOP_SHOT_FIELDS). Gives back the columns the list is to show
/// (with "columns").
fn sample_fields(password: &str, member: bool) -> Result<Vec<String>, String> {
    use fileflop_shared::api::{AdminOp, Op, OpRequest, RootKind, State};
    use fileflop_shared::fields::{column_id, Field, FieldKind, FieldSet};
    let f = |name: &str, kind: FieldKind, choices: &[&str]| Field { id: String::new(), name: name.into(), kind, choices: choices.iter().map(|c| c.to_string()).collect(), removed: false };
    let state = || -> Result<State, String> {
        match net::fetch_now("GET", "/api/state", Body::Empty)? {
            (200, bytes) => serde_json::from_slice(&bytes).map_err(|e| e.to_string()),
            (status, _) => Err(format!("The server refused its state ({status})")),
        }
    };
    let invoice = FieldSet { id: String::new(), name: "Invoice".into(), endings: vec!["pdf".into()], fields: vec![f("Number", FieldKind::Text, &[]), f("Date", FieldKind::Date, &[]), f("Amount", FieldKind::Number, &[]), f("Paid", FieldKind::YesNo, &[]), f("State", FieldKind::Choice, &["Open", "Paid", "Late"]), f("Order", FieldKind::Text, &[])] };
    ask("/api/admin", &AdminOp::SaveFieldSet(invoice))?;
    ask("/api/admin", &AdminOp::SaveFieldSet(FieldSet { id: String::new(), name: "Photo".into(), endings: Vec::new(), fields: vec![f("Place", FieldKind::Text, &[]), f("Taken", FieldKind::Date, &[])] }))?;
    // "Order" taken out again: kept, hidden.
    let sets = state()?.server.field_sets;
    let mut invoice = sets.iter().find(|s| s.name == "Invoice").cloned().ok_or("no set")?;
    invoice.fields.retain(|f| f.name != "Order");
    ask("/api/admin", &AdminOp::SaveFieldSet(invoice.clone()))?;
    let photo = sets.iter().find(|s| s.name == "Photo").cloned().ok_or("no set")?;
    let id = |s: &FieldSet, name: &str| s.fields.iter().find(|f| f.name == name).map(|f| f.id.clone()).unwrap_or_default();
    let give = |root: &str, path: &str, s: &FieldSet, values: &[(&str, &str)]| {
        let values = values.iter().map(|(k, v)| (id(s, k), v.to_string())).collect();
        ask("/api/op", &OpRequest { root: root.into(), op: Op::Fields { path: path.into(), set: s.id.clone(), values, remove: false } })
    };
    let home_of = |st: &State| st.roots.iter().find(|r| r.kind == RootKind::Home).map(|r| r.id.clone()).ok_or("no home".to_string());
    let home = home_of(&state()?)?;
    give(&home, "/Documents/Invoice 0042.pdf", &invoice, &[("Number", "2026-014"), ("Date", "2026-11-30"), ("Amount", "330.00"), ("Paid", "no"), ("State", "Open")])?;
    give(&home, "/Photos/Dunes.jpg", &photo, &[("Place", "Sand hills"), ("Taken", "2026-08-14")])?;
    if member {
        // A pdf of riley's own, with its fields.
        ask("/api/sign-in", &serde_json::json!({ "name": "riley", "password": password }))?;
        let theirs = home_of(&state()?)?;
        let url = net::url("/api/upload", &[("root", &theirs), ("dir", "/"), ("name", "Invoice 0043.pdf")]);
        match net::fetch_now("POST", &url, Body::Json("%PDF-1.4 made up".into()))? {
            (200..=299, _) => {}
            (status, _) => return Err(format!("The server refused the upload ({status})")),
        }
        give(&theirs, "/Invoice 0043.pdf", &invoice, &[("Number", "2026-015"), ("Amount", "80"), ("Paid", "yes"), ("State", "Paid")])?;
    }
    Ok(if std::env::var("FILEFLOP_SHOT_FIELDS").as_deref() == Ok("columns") { vec![column_id(&invoice.id, &id(&invoice, "Number")), column_id(&invoice.id, &id(&invoice, "Paid"))] } else { Vec::new() })
}

const TRIP: &str = "Train at 9:40, platform 4\nHotel: two nights, near the old harbour\n\nTo book:\n- bikes for Saturday\n- table for four on Sunday\n";

/// FILEFLOP_SHOT_PADS=shared: the admin's pad "Trip plans", shared with riley (can edit) and the group
/// "Kitchen" (can read), and riley's "Packing list", shared with the admin to read only.
fn sample_shared_pads(picture: &Picture, password: &str, add_riley: bool) -> Result<(), String> {
    use fileflop_shared::api::{AdminOp, GroupName};
    use fileflop_shared::pad::{PadGrant, PadInfo, PadNew, PadShareSet};
    if add_riley {
        ask("/api/admin", &AdminOp::AddPerson { maintainer: false, name: "riley".into(), display: "Riley".into(), password: password.into(), admin: false })?;
    }
    ask("/api/admin", &AdminOp::AddGroup { name: "Kitchen".into() })?;
    let got = |url: &str| -> Result<Vec<u8>, String> {
        match net::fetch_now("GET", url, Body::Empty)? {
            (200, bytes) => Ok(bytes),
            (status, _) => Err(format!("The server refused {url} ({status})")),
        }
    };
    let made = |title: &str, text: &str| -> Result<PadInfo, String> {
        let body = serde_json::to_string(&PadNew { title: title.into(), text: text.into() }).map_err(|e| e.to_string())?;
        match net::fetch_now("POST", "/api/pad/new", Body::Json(body))? {
            (200, bytes) => serde_json::from_slice(&bytes).map_err(|e| e.to_string()),
            (status, _) => Err(format!("The server refused a new pad ({status})")),
        }
    };
    let groups: Vec<GroupName> = serde_json::from_slice(&got("/api/groups")?).map_err(|e| e.to_string())?;
    let kitchen = groups.iter().find(|g| g.name == "Kitchen").map(|g| g.id.clone()).unwrap_or_default();
    ask("/api/sign-in", &serde_json::json!({ "name": "riley", "password": password }))?;
    let list = made("Packing list", "Rain jacket\nCharger and plug\nBooks for the train\n")?;
    ask("/api/pad/share", &PadShareSet { pad: list.id, grants: vec![PadGrant { person: picture.name.clone(), writable: false, ..Default::default() }] })?;
    ask("/api/sign-in", &serde_json::json!({ "name": picture.name, "password": picture.password }))?;
    // (A second later, so "Trip plans" is the newest: first in the list, and the pad that opens. Made, not
    // edited: an edit sent here would carry the page's own name and counter, and the page would take it for its own.)
    std::thread::sleep(std::time::Duration::from_millis(1100));
    let trip = made("Trip plans", &format!("{TRIP}- tickets for the museum\n"))?;
    let grants = vec![PadGrant { person: "riley".into(), writable: true, ..Default::default() }, PadGrant { group: kitchen, writable: false, ..Default::default() }];
    ask("/api/pad/share", &PadShareSet { pad: trip.id.clone(), grants })?;
    Ok(())
}

/// FILEFLOP_SHOT_COLLECTIONS=shared: the admin's "Website" shared with riley and the group "Photographers";
/// riley's empty "Riley's picks" shared with the admin.
fn sample_shared_collections(picture: &Picture, password: &str, add_riley: bool) -> Result<(), String> {
    use fileflop_shared::api::{AdminOp, GroupName};
    use fileflop_shared::collections::{CollectionDone, CollectionGrant, CollectionOp, CollectionView};
    if add_riley {
        ask("/api/admin", &AdminOp::AddPerson { maintainer: false, name: "riley".into(), display: "Riley".into(), password: password.into(), admin: false })?;
    }
    ask("/api/admin", &AdminOp::AddGroup { name: "Photographers".into() })?;
    let got = |url: &str| -> Result<Vec<u8>, String> {
        match net::fetch_now("GET", url, Body::Empty)? {
            (200, bytes) => Ok(bytes),
            (status, _) => Err(format!("The server refused {url} ({status})")),
        }
    };
    let groups: Vec<GroupName> = serde_json::from_slice(&got("/api/groups")?).map_err(|e| e.to_string())?;
    let group = groups.iter().find(|g| g.name == "Photographers").map(|g| g.id.clone()).unwrap_or_default();
    let list: Vec<CollectionView> = serde_json::from_slice(&got("/api/collections")?).map_err(|e| e.to_string())?;
    let website = list.iter().find(|c| c.name == "Website").map(|c| c.id.clone()).ok_or("The sample collection isn't there.")?;
    let grants = vec![CollectionGrant { person: "riley".into(), ..Default::default() }, CollectionGrant { group, ..Default::default() }];
    ask("/api/collection", &CollectionOp::Share { id: website, grants })?;
    ask("/api/sign-in", &serde_json::json!({ "name": "riley", "password": password }))?;
    let body = serde_json::to_string(&CollectionOp::Make { name: "Riley's picks".into(), things: Vec::new() }).map_err(|e| e.to_string())?;
    let picks: CollectionDone = match net::fetch_now("POST", "/api/collection", Body::Json(body))? {
        (200, bytes) => serde_json::from_slice(&bytes).map_err(|e| e.to_string())?,
        (status, _) => return Err(format!("The server refused a new collection ({status})")),
    };
    ask("/api/collection", &CollectionOp::Share { id: picks.id, grants: vec![CollectionGrant { person: picture.name.clone(), ..Default::default() }] })?;
    ask("/api/sign-in", &serde_json::json!({ "name": picture.name, "password": picture.password }))?;
    Ok(())
}

/// One change sent to the server before the page starts; anything but "done" is a failure.
fn ask<T: serde::Serialize>(url: &str, body: &T) -> Result<(), String> {
    let text = serde_json::to_string(body).map_err(|e| e.to_string())?;
    match net::fetch_now("POST", url, Body::Json(text))? {
        (200..=299, _) => Ok(()),
        (status, bytes) => Err(format!("The server refused {url} ({status}): {}", String::from_utf8_lossy(&bytes).trim())),
    }
}

/// FILEFLOP_SHOT_LIST="created,made_by,changed_by,tags,ending,rating,-size,-kind,-changed": the list's
/// columns switched on (or off, with a "-"); FILEFLOP_SHOT_WIDTHS="size=200,changed=90,details=500,columns=300":
/// widths as if pulled (a list column by its id, the details panel, the columns view).
fn shot_columns(p: &mut Prefs) {
    for c in std::env::var("FILEFLOP_SHOT_LIST").unwrap_or_default().split(',').map(str::trim).filter(|c| !c.is_empty()) {
        let (on, id) = match c.strip_prefix('-') {
            Some(id) => (false, id),
            None => (true, c),
        };
        match id {
            "size" => p.col_size = on,
            "kind" => p.col_kind = on,
            "changed" => p.col_changed = on,
            "rating" => p.col_rating = on,
            "created" => p.col_created = on,
            "made_by" => p.col_made_by = on,
            "changed_by" => p.col_changed_by = on,
            "tags" => p.col_tags = on,
            "ending" => p.col_ending = on,
            _ => {}
        }
    }
    for pair in std::env::var("FILEFLOP_SHOT_WIDTHS").unwrap_or_default().split(',') {
        let Some((id, w)) = pair.split_once('=') else { continue };
        let Ok(w) = w.trim().parse::<f32>() else { continue };
        match id.trim() {
            "details" => p.details_width = w,
            "columns" => p.columns_width = w,
            id => {
                p.list_widths.insert(id.to_string(), w);
            }
        }
    }
}

/// 1280×800, or FILEFLOP_SHOT_SIZE=WxH.
fn window_size() -> [f32; 2] {
    std::env::var("FILEFLOP_SHOT_SIZE")
        .ok()
        .and_then(|v| {
            let (w, h) = v.split_once('x')?;
            Some([w.parse().ok()?, h.parse().ok()?])
        })
        .unwrap_or([1280.0, 800.0])
}

/// FILEFLOP_SHOT_CLICK="x,y;x,y": where to click before the picture ("r:x,y": a right click there; "d:x,y": a
/// double click).
fn clicks() -> Vec<(egui::Pos2, egui::PointerButton, bool)> {
    let text = std::env::var("FILEFLOP_SHOT_CLICK").unwrap_or_default();
    text.split(';')
        .filter_map(|c| {
            let c = c.trim();
            let (button, double, c) = match (c.strip_prefix("r:"), c.strip_prefix("d:")) {
                (Some(rest), _) => (egui::PointerButton::Secondary, false, rest),
                (_, Some(rest)) => (egui::PointerButton::Primary, true, rest),
                _ => (egui::PointerButton::Primary, false, c),
            };
            let (x, y) = c.split_once(',')?;
            Some((egui::pos2(x.trim().parse().ok()?, y.trim().parse().ok()?), button, double))
        })
        .take(8)
        .collect()
}

/// The frame at which the click with this number goes down (it comes up on the next one).
fn click_frame(n: usize) -> u32 {
    40 + 20 * n as u32
}

/// The page, with a count of its frames.
struct Taker {
    app: FileflopApp,
    frames: u32,
    started: Instant,
    asked: bool,
    file: PathBuf,
    outcome: Outcome,
    clicks: Vec<(egui::Pos2, egui::PointerButton, bool)>,
    place_set: bool,
    /// FILEFLOP_SHOT_STALE: the file was changed behind the editor.
    staled: bool,
    /// FILEFLOP_SHOT_DIALOG_FIRST: the frame at which FILEFLOP_SHOT_DIALOG takes the first dialog's place.
    dialog_at: Option<u32>,
    /// FILEFLOP_SHOT_PADS=pasted: files were put into the open pad.
    pasted: bool,
    /// FILEFLOP_SHOT_PLACE=collection:lent:<name>: the folder of the open collection to walk into, once it is listed.
    walk: Option<String>,
    /// FILEFLOP_SHOT_EDIT_MOUNT=<name> (with FILEFLOP_SHOT_PLACE=panel:mounts): that storage's form to change it,
    /// opened once it is listed; "page:<name>": only its page.
    mount_edit: Option<String>,
}

/// A dialog for FILEFLOP_SHOT_DIALOG, by its name.
fn shot_dialog(app: &FileflopApp, name: &str) -> Option<crate::app::Dialog> {
    use crate::app::Dialog;
    let one = || vec![PathBuf::from("/Photos/Dunes.jpg")];
    let three = || vec![PathBuf::from("/Photos/Dunes.jpg"), PathBuf::from("/Photos"), PathBuf::from("/Projects")];
    Some(match name {
        "encrypt" => app.encrypt_dialog(vec![PathBuf::from("/Photos")], false),
        "ask" => app.encrypt_dialog(vec![PathBuf::from("/Photos")], true),
        "made" => Dialog::MadePassword { password: "Tq7mWzKe4hRbXa9sVnPd3cLf".into(), name: "Photos.zip".into() },
        "delete" => Dialog::Delete { paths: one() },
        "delete-many" => Dialog::Delete { paths: three() },
        "for-good" => Dialog::DeleteForGood { paths: one() },
        "for-good-many" => Dialog::DeleteForGood { paths: three() },
        "rename" => Dialog::Rename { path: one()[0].clone(), name: "Dunes.jpg".into() },
        "new-folder" => Dialog::NewFolder { name: "New folder".into() },
        "zip" => Dialog::ZipName { paths: three(), name: "Archive".into() },
        "zip-password" => Dialog::ZipPassword { path: PathBuf::from("/Photos/Holiday.zip"), typed: String::new(), shown: false, wrong: false },
        "zip-password-wrong" => Dialog::ZipPassword { path: PathBuf::from("/Photos/Holiday.zip"), typed: String::new(), shown: false, wrong: true },
        "empty-trash" => Dialog::EmptyTrash,
        "move" => Dialog::Target { paths: one(), copy: false, target: app.home.clone() },
        "new-folder-with" => Dialog::NewFolderWith { name: "New folder".into(), paths: three() },
        "share-link" => Dialog::Share { rel: "Photos/Dunes.jpg".into(), days: Some(7) },
        "share-with" => Dialog::ShareWith { rel: "Photos".into(), chosen: Default::default(), writable: false },
        "remote-delete" => Dialog::RemoteDelete { name: "Old report.pdf".into(), is_dir: false },
        "welcome" => Dialog::Welcome { samples: true, name: String::new(), password: String::new(), error: None },
        // (With FILEFLOP_SHOT_PADS=shared: the admin's "Trip plans", as it is shared.)
        "pad-share" => {
            let pad = app.pads.list.iter().find(|p| p.title == "Trip plans");
            let chosen = pad.map(|p| p.shared_with.iter().map(|g| (if g.group.is_empty() { g.person.clone() } else { format!("{}{}", crate::app::GROUP_MARK, g.group) }, g.writable)).collect()).unwrap_or_default();
            Dialog::PadShare(crate::pad_share::Ask { pad: pad.map(|p| p.id.clone()).unwrap_or_default(), title: "Trip plans".into(), chosen })
        }
        // (With FILEFLOP_SHOT_COLLECTIONS=shared: "Website", as it is shared.)
        "collection-share" => {
            let c = app.collections.list.iter().find(|c| c.name == "Website")?;
            app.collection_share_dialog(c)
        }
        _ => return None,
    })
}

impl Taker {
    fn finish(&self, ctx: &egui::Context, result: Result<(), String>) {
        *self.outcome.lock().unwrap_or_else(|e| e.into_inner()) = Some(result);
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }
}

impl eframe::App for Taker {
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        for (n, (pos, button, double)) in self.clicks.iter().enumerate() {
            let down = click_frame(n);
            if self.frames + 1 == down {
                raw.events.push(egui::Event::PointerMoved(*pos));
            }
            // (A double click: down and up twice, in the four frames after one another.)
            let last = if *double { down + 3 } else { down + 1 };
            if (down..=last).contains(&self.frames) {
                raw.events.push(egui::Event::PointerButton { pos: *pos, button: *button, pressed: (self.frames - down) % 2 == 0, modifiers: Default::default() });
            }
        }
        // FILEFLOP_SHOT_DRAG="x,y;x,y": pressed at the first place, moved to the second over some frames,
        // let go there (FILEFLOP_SHOT_DRAG_HOLD=1: kept held, so the picture shows the drag itself).
        if let Ok(text) = std::env::var("FILEFLOP_SHOT_DRAG") {
            let ends: Vec<egui::Pos2> = text.split(';').filter_map(|c| c.split_once(',')).filter_map(|(x, y)| Some(egui::pos2(x.trim().parse().ok()?, y.trim().parse().ok()?))).collect();
            if let [from, to] = ends[..] {
                // (FILEFLOP_SHOT_DRAG_AT=<frame>: begun then instead, when what is dragged over comes later.)
                let start = std::env::var("FILEFLOP_SHOT_DRAG_AT").ok().and_then(|v| v.parse().ok()).unwrap_or(click_frame(self.clicks.len()) + 6);
                let hold = std::env::var("FILEFLOP_SHOT_DRAG_HOLD").is_ok();
                // (FILEFLOP_SHOT_COPY=1: Ctrl/Cmd+C a little after it is let go; what is copied is written out.)
                if self.frames == start + 16 && !hold && std::env::var("FILEFLOP_SHOT_COPY").is_ok() {
                    raw.events.push(egui::Event::Copy);
                }
                let button = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
                match self.frames {
                    f if f + 1 == start => raw.events.push(egui::Event::PointerMoved(from)),
                    f if f == start => raw.events.push(button(from, true)),
                    f if f > start && f <= start + 10 => raw.events.push(egui::Event::PointerMoved(from + (to - from) * ((f - start) as f32 / 10.0))),
                    f if f == start + 12 && !hold => raw.events.push(button(to, false)),
                    f if f > start + 10 && hold => raw.events.push(egui::Event::PointerMoved(to + egui::vec2((f % 2) as f32, 0.0))),
                    _ => {}
                }
            }
        }
        // FILEFLOP_SHOT_FIND=<words>: Ctrl+F, the words typed, then the keys of FILEFLOP_SHOT_PRESS (before
        // the clicks, which begin at frame 40). Without FILEFLOP_SHOT_FIND the keys are pressed from frame 70, once
        // the page has what it asked for ("alt+ArrowDown": with Alt held).
        let find = std::env::var("FILEFLOP_SHOT_FIND").ok();
        let at = if find.is_some() { 28 } else { 60 };
        let key = |key, modifiers, pressed| egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers };
        if let Some(words) = find {
            if self.frames == at || self.frames == at + 1 {
                raw.events.push(key(egui::Key::F, egui::Modifiers::COMMAND, self.frames == at));
            }
            if self.frames == at + 4 {
                raw.events.push(egui::Event::Text(words));
            }
        }
        let presses = std::env::var("FILEFLOP_SHOT_PRESS").unwrap_or_default();
        for (n, press) in presses.split(';').filter(|p| !p.trim().is_empty()).enumerate() {
            let down = at + 10 + 6 * n as u32;
            if self.frames != down && self.frames != down + 1 {
                continue;
            }
            // ("paste:a\nb": that pasted, "\n" a line end.)
            if let Some(text) = press.trim().strip_prefix("paste:") {
                if self.frames == down {
                    raw.events.push(egui::Event::Paste(text.replace("\\n", "\n")));
                }
                continue;
            }
            // ("copy": what the browser sends for Ctrl/Cmd+C; what is copied is written out, see `ui`.)
            if press.trim() == "copy" {
                if self.frames == down {
                    raw.events.push(egui::Event::Copy);
                }
                continue;
            }
            // ("type:words": those words typed.)
            if let Some(words) = press.trim().strip_prefix("type:") {
                if self.frames == down {
                    raw.events.push(egui::Event::Text(words.to_string()));
                }
                continue;
            }
            let (modifiers, name) = match press.trim().split_once('+') {
                Some(("shift", k)) => (egui::Modifiers::SHIFT, k),
                Some(("alt", k)) => (egui::Modifiers::ALT, k),
                Some(("cmd", k)) => (egui::Modifiers::COMMAND, k),
                _ => (egui::Modifiers::NONE, press.trim()),
            };
            if let Some(k) = egui::Key::from_name(name) {
                raw.events.push(key(k, modifiers, self.frames == down));
            }
        }
        // (FILEFLOP_SHOT_SCROLL_SIDE=300: the same, sideways, at the same place.)
        let side = std::env::var("FILEFLOP_SHOT_SCROLL_SIDE").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0);
        if let Some(down) = std::env::var("FILEFLOP_SHOT_SCROLL").ok().and_then(|v| v.parse::<f32>().ok()) {
            // Over the middle of the page, a little after the last click.
            let at = click_frame(self.clicks.len()) + 5;
            // (FILEFLOP_SHOT_SCROLL_AT="x,y": over that place instead, the side list say.)
            let middle = std::env::var("FILEFLOP_SHOT_SCROLL_AT").ok().and_then(|t| t.split_once(',').and_then(|(x, y)| Some(egui::pos2(x.trim().parse().ok()?, y.trim().parse().ok()?)))).unwrap_or_else(|| ctx.content_rect().center());
            if self.frames + 1 == at {
                raw.events.push(egui::Event::PointerMoved(middle));
            }
            if self.frames == at {
                raw.events.push(egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: egui::vec2(-side, -down), phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Unknown, modifiers: Default::default() });
            }
        }
        self.app.raw_input_hook(ctx, raw);
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        // What the last frame asked of the server is asked now, between two frames.
        net::run_waiting();
        // (The split view's pads get colours once they are there.)
        if self.place_set && self.app.settings.pads_split && self.app.settings.pad_colors.is_empty() {
            for (i, pad) in self.app.pads.list.iter().take(6).enumerate() {
                self.app.settings.pad_colors.insert(pad.id.clone(), [5u8, 1, 4, 2, 6, 3][i]);
            }
        }
        if !self.place_set && self.frames >= 20 && self.app.settled() {
            self.place_set = true;
            match std::env::var("FILEFLOP_SHOT_PLACE").as_deref() {
                Ok("settings") => self.app.go(crate::app::Place::Settings),
                Ok("sign-in-screen") => self.app.sign_out(),
                Ok("compare") => {
                    let old = "# Garden plan\n\nA plan for the spring beds.\n\n## This week\n\n- Order seeds\n- Clean the shed\n- Dig the north bed\n\n## Beds\n\nNorth: beans, 4 rows\nSouth: tomatoes, 6 rows\nEast: lettuce, 12 rows\n\nWater early in the morning.\n";
                    let new = "# Garden plan\n\nA plan for the spring and summer beds.\n\n## This week\n\n- Order seeds\n- Dig the north bed\n- Plant the beans\n- Mend the fence\n\n## Beds\n\nNorth: beans, 4 rows\nSouth: tomatoes, 8 rows\nEast: lettuce, 12 rows\n\nWater early in the morning.\nNever at noon.\n";
                    self.app.compare_texts(["Garden plan (March).md", "Garden plan.md"], [old, new]);
                }
                Ok("pads-split") => self.app.settings.pads_split = true,
                Ok("pads") => {
                    self.app.go(crate::app::Place::Pads);
                    self.app.pads.filter = std::env::var("FILEFLOP_SHOT_PAD_FILTER").unwrap_or_default();
                }
                Ok("shared") => self.app.go(crate::app::Place::Shared),
                Ok("starred") => self.app.go(crate::app::Place::Starred),
                Ok("collection") => {
                    if let Some(c) = self.app.collections.list.first() {
                        self.app.go(crate::app::Place::Collection(c.id.clone()));
                    }
                }
                Ok(p) if p.starts_with("collection:lent") => {
                    if let Some(c) = self.app.collections.list.iter().find(|c| c.lent()) {
                        self.app.go(crate::app::Place::Collection(c.id.clone()));
                    }
                    self.walk = p.strip_prefix("collection:lent:").map(str::to_string);
                }
                Ok(p) if p.starts_with("search:") => {
                    self.app.go(crate::app::Place::Search);
                    self.app.search = p["search:".len()..].to_string();
                    self.app.refresh_items();
                }
                Ok("search") => {
                    self.app.search = std::env::var("FILEFLOP_SHOT_SEARCH").unwrap_or_else(|_| "shelves".into());
                    self.app.go(crate::app::Place::Search);
                }
                Ok(p) if p.starts_with("look:") || p.starts_with("edit:") => {
                    let path = std::path::PathBuf::from(&p[5..]);
                    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                    let size = 4000;
                    let modified = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() - 3600).unwrap_or(0);
                    let e = crate::model::Entry { kind: crate::model::kind_of(&name, false), name, is_dir: false, size, modified, path: path.clone() };
                    self.app.go(crate::app::Place::Files(path.parent().map(|d| d.to_path_buf()).unwrap_or_default()));
                    self.app.md_as_text = std::env::var("FILEFLOP_SHOT_MD").as_deref() == Ok("text");
                    if p.starts_with("look:") {
                        self.app.open_viewer(e);
                        if let Some(v) = self.app.viewer.as_mut() {
                            v.shaped.as_text = self.app.md_as_text;
                        }
                    } else {
                        self.app.open_text_editor(&e);
                    }
                }
                Ok(p) if p.starts_with("folder:") => self.app.go(crate::app::Place::Files(PathBuf::from(&p["folder:".len()..]))),
                Ok("panel") => self.app.open_panel(None),
                Ok(p) if p.starts_with("panel:") => self.app.open_panel(Some(&p["panel:".len()..])),
                _ => {}
            }
            if let Ok(a) = std::env::var("FILEFLOP_SHOT_ADDRESS") {
                let home = self.app.roots.first().map(|r| r.id.clone()).unwrap_or_default();
                self.app.go_address(&a.replace("{home}", &home));
            }
            match std::env::var("FILEFLOP_SHOT_DIALOG_FIRST") {
                Ok(first) => {
                    self.app.dialog = shot_dialog(&self.app, &first);
                    self.dialog_at = Some(self.frames + 20);
                }
                Err(_) => self.app.dialog = std::env::var("FILEFLOP_SHOT_DIALOG").ok().and_then(|d| shot_dialog(&self.app, &d)),
            }
        }
        if self.place_set && self.app.uploads.batches.is_empty() {
            if let Ok(kind) = std::env::var("FILEFLOP_SHOT_UPLOAD") {
                crate::uploads::made_up(&mut self.app.uploads, &kind);
            }
        }
        if !self.pasted && std::env::var("FILEFLOP_SHOT_PADS").as_deref() == Ok("pasted") && self.app.pads.open.is_some() && self.frames > 40 {
            // (As a paste would: the same upload and the same edit; the made-up file holds only a few words.)
            self.pasted = true;
            let made_up = || Body::Json("not really a picture".into());
            self.app.pad_put_files(vec![("Pasted picture.png".into(), made_up()), ("Pasted picture.png".into(), made_up())]);
        }
        if self.dialog_at == Some(self.frames) {
            self.app.dialog = std::env::var("FILEFLOP_SHOT_DIALOG").ok().and_then(|d| shot_dialog(&self.app, &d));
            if matches!(self.app.dialog, Some(crate::app::Dialog::PadShare(_)) | Some(crate::app::Dialog::Collection(_))) && self.app.people.is_none() {
                self.app.load_people();
            }
        }
        if let Some(name) = self.mount_edit.clone() {
            let (page_only, name) = match name.strip_prefix("page:") {
                Some(n) => (true, n.to_string()),
                None => (false, name),
            };
            if let Some(m) = self.app.admin.mounts.iter().find(|m| m.name == name).cloned() {
                self.mount_edit = None;
                self.app.forms.place_open = Some(m.id.clone());
                self.app.forms.mount_edit = if page_only { None } else { crate::panel::MountEdit::of(&m) };
                // A made-up answer of "Try it" (nothing is connected for a picture): =works or =failed.
                if let (Some(e), Ok(how)) = (self.app.forms.mount_edit.as_mut(), std::env::var("FILEFLOP_SHOT_MOUNT_TRIED")) {
                    e.fields.tried = Some(if how == "failed" { ("The SMB server refused the user name or password.".into(), true) } else { (crate::lang::tn(12, "Works: 1 thing in the top folder.", "Works: {n} things in the top folder."), false) });
                }
            }
        }
        if let Some(name) = self.walk.clone() {
            if let Some(e) = self.app.items.iter().find(|e| e.is_dir && e.name == name).cloned() {
                self.walk = None;
                self.app.actions.push(crate::app::Action::Open(e));
            }
        }
        if !self.staled && std::env::var("FILEFLOP_SHOT_STALE").is_ok() {
            if let Some(ed) = self.app.text_editor.as_ref().filter(|e| !e.loading && e.failed.is_none()) {
                self.staled = true;
                let body = fileflop_shared::api::TextSave { root: ed.root.clone(), path: ed.path.clone(), text: "Changed in another tab.\n".into(), stamp: String::new(), overwrite: true };
                if let Err(e) = ask("/api/text/save", &body) {
                    self.finish(ui.ctx(), Err(e));
                    return;
                }
            }
        }
        if let Ok(how) = std::env::var("FILEFLOP_SHOT_AS_PDF") {
            shot_as_pdf(&mut self.app, &how);
        }
        self.app.ui(ui, frame);
        // What the page copied is written out instead of put on this computer's clipboard (plan 053).
        let copied: Vec<String> = ui.ctx().output(|o| o.commands.iter().filter_map(|c| if let egui::OutputCommand::CopyText(t) = c { Some(t.clone()) } else { None }).collect());
        if !copied.is_empty() {
            ui.ctx().output_mut(|o| o.commands.retain(|c| !matches!(c, egui::OutputCommand::CopyText(_))));
            for t in copied {
                eprintln!("copied: {t:?}");
            }
        }

        let ctx = ui.ctx().clone();
        self.frames += 1;
        // Keep drawing though the window is not in front.
        ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaintWhileHidden);
        ctx.request_repaint();
        if self.outcome.lock().unwrap_or_else(|e| e.into_inner()).is_some() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        if self.asked {
            if self.started.elapsed() > GIVE_UP {
                self.finish(&ctx, Err("The picture never arrived.".into()));
            }
            return;
        }
        // (More than three clicks: the picture waits for the last of them.)
        // (And a scroll, which comes a little after the last click.)
        let mut after_clicks = self.clicks.len().checked_sub(1).map(|n| click_frame(n) + 20).unwrap_or(0);
        if std::env::var("FILEFLOP_SHOT_SCROLL").is_ok() {
            after_clicks = after_clicks.max(click_frame(self.clicks.len()) + 20);
        }
        if self.frames >= FRAMES.max(after_clicks) && (self.app.settled() || self.started.elapsed() > WAIT_FOR_SERVER) {
            self.asked = true;
            if std::env::var("FILEFLOP_SHOT_ADDRESS").is_ok() {
                let at = self.app.where_now().map(|w| crate::address::to_address(&w)).unwrap_or_default();
                eprintln!("address: #{at}\ntitle: {}", self.app.address_title());
            }
            let (file, outcome, wake) = (self.file.clone(), self.outcome.clone(), ctx.clone());
            ctx.request_screenshot(move |image| {
                let (w, h) = (image.width() as u32, image.height() as u32);
                let mut bytes = Vec::with_capacity((w * h * 4) as usize);
                for p in &image.pixels {
                    bytes.extend_from_slice(&p.to_array());
                }
                let saved = match image::RgbaImage::from_raw(w, h, bytes) {
                    Some(img) => img.save_with_format(&file, image::ImageFormat::Png).map_err(|e| format!("The picture couldn't be saved: {e}")),
                    None => Err("The picture came back in a size that doesn't fit.".into()),
                };
                *outcome.lock().unwrap_or_else(|e| e.into_inner()) = Some(saved);
                wake.request_repaint();
            });
        }
    }
}
