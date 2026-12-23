//! Files and folders as Fileflop sees them: what kind each one is, listing, sorting and wording.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Fileflop's own folder inside the home folder (trash and notes about files); never listed.
pub const OWN_DIR: &str = ".fileflop";

/// The start of the name of a file on its way in (a save from an editor, written beside the file and then
/// renamed over it). Like `OWN_DIR`, never listed, read, zipped, copied or taken as a name.
pub const SAVING_PREFIX: &str = ".fileflop-saving-";

/// A name Fileflop keeps for itself inside folders: its own folder, or a file on its way in.
pub fn is_own(name: &str) -> bool {
    name == OWN_DIR || name.starts_with(SAVING_PREFIX)
}

// ───────────────────────── files Fileflop encrypts itself ─────────────────────────
//
// In a folder where encryption is (or was) switched on, a file can be on the disk under its name with
// `.ffenc` after it (the server's sealed.rs). Everything the page sees and everything kept about a file (stars,
// notes, comments, collections, links) uses the name without the ending. That is decided here, by the name
// and the folder alone, never by what is on the disk: so the key of a file that was just moved or removed is
// still the same.

/// What a sealed file's name ends in on the disk.
pub const SEALED_ENDING: &str = ".ffenc";
/// The content of one block of a sealed file, the check bytes after each block, and what is before the first.
pub const SEALED_BLOCK: u64 = 64 * 1024;
pub const SEALED_TAG: u64 = 16;
pub const SEALED_HEADER: u64 = 80;

/// How long the content of a sealed file is, from its size on the disk. None: too short to be one.
pub fn sealed_plain_size(stored: u64) -> Option<u64> {
    let body = stored.checked_sub(SEALED_HEADER)?;
    let blocks = body.div_ceil(SEALED_BLOCK + SEALED_TAG);
    if blocks == 0 {
        return None;
    }
    body.checked_sub(blocks * SEALED_TAG)
}

/// One folder where sealed files are shown under their names and opened; `encrypt`: new files are sealed.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone, Debug, PartialEq)]
struct SealedRoot {
    /// Who said so (one running server, or 0 for a test's own): a server replaces only its own.
    owner: u64,
    folder: PathBuf,
    encrypt: bool,
}

#[cfg(not(target_arch = "wasm32"))]
static SEALED_ROOTS: std::sync::RwLock<Vec<SealedRoot>> = std::sync::RwLock::new(Vec::new());

/// The folders of one server where sealed files are known, replacing what that server said before. The
/// folders must be as `canonicalize` gives them: paths are compared with them as they are.
#[cfg(not(target_arch = "wasm32"))]
pub fn set_sealed_roots(owner: u64, roots: Vec<(PathBuf, bool)>) {
    let mut all = SEALED_ROOTS.write().unwrap_or_else(|e| e.into_inner());
    all.retain(|r| r.owner != owner);
    all.extend(roots.into_iter().map(|(folder, encrypt)| SealedRoot { owner, folder, encrypt }));
}

/// Whether sealed files are known at `path` (the deepest such folder it is in decides): Some(true) when new
/// files are sealed there too, Some(false) when they are only opened, None when not at all.
#[cfg(not(target_arch = "wasm32"))]
pub fn sealing_of(path: &Path) -> Option<bool> {
    sealing_at(path).map(|(_, encrypt)| encrypt)
}

/// The same, with the server that said so (it holds the key).
#[cfg(not(target_arch = "wasm32"))]
pub fn sealing_at(path: &Path) -> Option<(u64, bool)> {
    let all = SEALED_ROOTS.read().unwrap_or_else(|e| e.into_inner());
    all.iter().filter(|r| path.starts_with(&r.folder)).max_by_key(|r| r.folder.as_os_str().len()).map(|r| (r.owner, r.encrypt))
}

/// Is `path` the name of a sealed file: ending in `.ffenc`, in a folder where sealed files are known?
#[cfg(not(target_arch = "wasm32"))]
pub fn is_sealed_name(path: &Path) -> bool {
    path.file_name().is_some_and(|n| {
        let n = n.to_string_lossy();
        n.len() > SEALED_ENDING.len() && n.ends_with(SEALED_ENDING)
    }) && sealing_of(path).is_some()
}

/// The name of a file or folder as people see it: a sealed file's without the ending.
#[cfg(not(target_arch = "wasm32"))]
pub fn shown_name(path: &Path) -> String {
    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    if is_sealed_name(path) {
        name[..name.len() - SEALED_ENDING.len()].to_string()
    } else {
        name
    }
}

/// `path` as people see it: with a sealed file's ending dropped.
#[cfg(not(target_arch = "wasm32"))]
pub fn shown_path(path: &Path) -> PathBuf {
    if is_sealed_name(path) {
        path.with_file_name(shown_name(path))
    } else {
        path.to_path_buf()
    }
}

/// The file on the disk that people see as `shown`: that path, or where sealed files are known the same
/// name with the ending when that is what is there (the newer of the two when both are).
#[cfg(not(target_arch = "wasm32"))]
pub fn stored_of(shown: &Path) -> PathBuf {
    if sealing_of(shown).is_none() {
        return shown.to_path_buf();
    }
    newer_of_twins(shown).unwrap_or_else(|| shown.to_path_buf())
}

/// The other kind of the same shown name: `a.txt.ffenc` for `a.txt` and the other way round.
#[cfg(not(target_arch = "wasm32"))]
pub fn sealed_twin(path: &Path) -> Option<PathBuf> {
    let name = path.file_name()?.to_string_lossy().to_string();
    Some(match name.strip_suffix(SEALED_ENDING).filter(|n| !n.is_empty()) {
        Some(plain) => path.with_file_name(plain),
        None => path.with_file_name(format!("{name}{SEALED_ENDING}")),
    })
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub enum Kind {
    Folder,
    Image,
    /// Pictures the built-in decoder can't read (HEIC, SVG, RAW, PSD): a helper program draws them.
    ImageExtra,
    Video,
    Audio,
    Pdf,
    Doc,
    Sheet,
    Slides,
    Text,
    Code,
    Archive,
    Model3d,
    /// Programs and installers (`exe`, `msi`, `apk`, `deb`, …): never shown, downloaded (`opening.rs`).
    Program,
    Other,
}

pub fn ext_of(name: &str) -> String {
    Path::new(name).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}

pub fn kind_of(name: &str, is_dir: bool) -> Kind {
    if is_dir {
        return Kind::Folder;
    }
    match ext_of(name).as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "tif" | "tiff" | "ico" => Kind::Image,
        "heic" | "heif" | "svg" | "psd" | "raw" | "cr2" | "nef" | "arw" | "dng" | "avif" | "jp2" | "exr" => Kind::ImageExtra,
        "mp4" | "mov" | "mkv" | "avi" | "webm" | "m4v" | "wmv" | "flv" | "mpg" | "mpeg" | "3gp" => Kind::Video,
        "mp3" | "wav" | "flac" | "ogg" | "m4a" | "aac" | "opus" | "aiff" | "wma" => Kind::Audio,
        "pdf" => Kind::Pdf,
        "doc" | "docx" | "odt" | "rtf" | "pages" | "docm" | "dotx" | "dotm" | "ott" | "fodt" => Kind::Doc,
        "xls" | "xlsx" | "ods" | "numbers" | "xlsm" | "xlsb" => Kind::Sheet,
        "ppt" | "pptx" | "odp" | "key" | "pptm" | "potx" | "ppsx" | "pot" | "pps" | "deckcraft" => Kind::Slides,
        "txt" | "md" | "markdown" | "csv" | "tsv" | "log" | "eml" | "ini" | "cfg" | "conf" | "env" | "srt" => Kind::Text,
        "rs" | "py" | "js" | "ts" | "jsx" | "tsx" | "html" | "htm" | "css" | "scss" | "json" | "jsonl" | "geojson" | "yaml" | "yml" | "toml" | "xml" | "sh" | "bash" | "zsh"
        | "c" | "h" | "cpp" | "hpp" | "java" | "kt" | "go" | "rb" | "php" | "swift" | "sql" | "lua" | "cs" | "dart" | "gradle" | "bat" | "ps1" => Kind::Code,
        "zip" | "tar" | "gz" | "tgz" | "bz2" | "xz" | "7z" | "rar" | "dmg" | "iso" | "img" => Kind::Archive,
        "exe" | "msi" | "dll" | "com" | "scr" | "apk" | "deb" | "rpm" | "pkg" | "appimage" | "jar" | "msix" | "appx" => Kind::Program,
        "stl" => Kind::Model3d,
        _ => Kind::Other,
    }
}

impl Kind {
    /// Short words for the "Type" column, in the page's language (`words`; the server's stay English).
    /// Each kind is one whole sentence with the ending as a hole, so a language can put it where it goes.
    pub fn label(self, name: &str) -> String {
        use crate::words::{t, tf};
        let ending = ext_of(name).to_uppercase();
        let plain = ending.is_empty();
        let e: &[(&str, &dyn std::fmt::Display)] = &[("ending", &ending)];
        match self {
            Kind::Folder => t("Folder").into(),
            Kind::Image | Kind::ImageExtra if plain => t("picture").into(),
            Kind::Image | Kind::ImageExtra => tf("{ending} picture", e),
            Kind::Video if plain => t("video").into(),
            Kind::Video => tf("{ending} video", e),
            Kind::Audio if plain => t("sound").into(),
            Kind::Audio => tf("{ending} sound", e),
            Kind::Pdf => t("PDF document").into(),
            Kind::Doc if plain => t("document").into(),
            Kind::Doc => tf("{ending} document", e),
            Kind::Sheet if plain => t("spreadsheet").into(),
            Kind::Sheet => tf("{ending} spreadsheet", e),
            Kind::Slides if plain => t("slides").into(),
            Kind::Slides => tf("{ending} slides", e),
            Kind::Text if plain => t("text").into(),
            Kind::Text => tf("{ending} text", e),
            Kind::Code if plain => t("code").into(),
            Kind::Code => tf("{ending} code", e),
            Kind::Archive if crate::opening::DISK_IMAGES.contains(&ext_of(name).as_str()) => tf("{ending} disk image", e),
            Kind::Archive if plain => t("archive").into(),
            Kind::Archive => tf("{ending} archive", e),
            Kind::Model3d => t("3D model").into(),
            Kind::Program if plain => t("program").into(),
            Kind::Program => tf("{ending} program", e),
            Kind::Other if plain => t("File").into(),
            Kind::Other => tf("{ending} file", e),
        }
    }

    pub fn is_picture(self) -> bool {
        matches!(self, Kind::Image | Kind::ImageExtra)
    }

}

/// On the server `path` is where the file is; in the page it is the path inside the folder being shown,
/// starting with "/" (the folder itself).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Entry {
    pub path: PathBuf,
    pub name: String,
    pub is_dir: bool,
    pub size: u64,
    /// Seconds since 1970.
    pub modified: u64,
    pub kind: Kind,
}

#[cfg(not(target_arch = "wasm32"))]
impl Entry {
    pub fn from_path(path: &Path) -> Option<Entry> {
        Self::from_metadata(path, &std::fs::metadata(path).ok()?)
    }

    pub fn from_metadata(path: &Path, md: &std::fs::Metadata) -> Option<Entry> {
        path.file_name()?;
        // A sealed file: under its own name, with the size of its content.
        let sealed = is_sealed_name(path);
        let name = shown_name(path);
        let is_dir = md.is_dir();
        Some(Entry {
            path: path.to_path_buf(),
            kind: kind_of(&name, is_dir),
            name,
            is_dir,
            size: if is_dir {
                0
            } else if sealed {
                sealed_plain_size(md.len()).unwrap_or(md.len())
            } else {
                md.len()
            },
            modified: md.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0),
        })
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn hidden(name: &str) -> bool {
    name.starts_with('.')
}

/// What's directly inside a folder.
#[cfg(not(target_arch = "wasm32"))]
pub fn list_dir(dir: &Path, show_hidden: bool) -> Vec<Entry> {
    let mut out = Vec::new();
    let Ok(rd) = std::fs::read_dir(dir) else { return out };
    for item in rd.flatten() {
        let name = item.file_name().to_string_lossy().to_string();
        if is_own(&name) || (!show_hidden && hidden(&name)) {
            continue;
        }
        if let Some(e) = Entry::from_path(&item.path()) {
            out.push(e);
        }
    }
    deduplicate_twins(dir, &mut out, |e| e);
    out
}

#[cfg(not(target_arch = "wasm32"))]
pub fn deduplicate_twins<T>(dir: &Path, out: &mut Vec<T>, entry: impl Fn(&T) -> &Entry) {
    // Both kinds of one name (a crash between writing one and removing the other, or another program): the
    // newer one is the file, as `newer_of_twins` says for every other request too.
    if sealing_of(dir).is_some() {
        use std::collections::HashSet;
        let paths: HashSet<&Path> = out.iter().map(|row| entry(row).path.as_path()).collect();
        let mut losers = HashSet::new();
        for e in out.iter().map(&entry).filter(|e| is_sealed_name(&e.path)) {
            let Some(plain) = sealed_twin(&e.path) else { continue };
            if paths.contains(plain.as_path()) {
                let keep_plain = newer_of_twins(&plain).as_ref() == Some(&plain);
                losers.insert(if keep_plain { e.path.clone() } else { plain });
            }
        }
        if !losers.is_empty() {
            out.retain(|row| !losers.contains(&entry(row).path));
        }
    }
}

/// Of a name that is there both plain and sealed, the one that is the file: the one changed last (the sealed
/// one when they are as old). None when neither is there. `path` is either of the two.
#[cfg(not(target_arch = "wasm32"))]
pub fn newer_of_twins(path: &Path) -> Option<PathBuf> {
    let twin = sealed_twin(path)?;
    let (plain, sealed) = if path.to_string_lossy().ends_with(SEALED_ENDING) { (twin, path.to_path_buf()) } else { (path.to_path_buf(), twin) };
    let time = |p: &Path| std::fs::symlink_metadata(p).ok().map(|m| m.modified().unwrap_or(std::time::UNIX_EPOCH));
    match (time(&plain), time(&sealed)) {
        (Some(a), Some(b)) => Some(if a > b { plain } else { sealed }),
        (Some(_), None) => Some(plain),
        (None, Some(_)) => Some(sealed),
        (None, None) => None,
    }
}

/// Everything below a folder (folders included), up to `cap` entries.
#[cfg(not(target_arch = "wasm32"))]
pub fn walk(root: &Path, show_hidden: bool, cap: usize) -> Vec<Entry> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for e in list_dir(&dir, show_hidden) {
            if out.len() >= cap {
                return out;
            }
            // Links to folders aren't followed: a loop would never end.
            if e.is_dir && !std::fs::symlink_metadata(&e.path).map(|m| m.file_type().is_symlink()).unwrap_or(true) {
                stack.push(e.path.clone());
            }
            out.push(e);
        }
    }
    out
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum SortKey {
    Name,
    Size,
    Kind,
    Modified,
    /// Highest rated first when going down; the ratings come from the notes about files.
    Rating,
    /// When the file was made, as the file system says (the page asks for it: `columns::About`).
    Created,
    /// The ending of the name ("pdf", "docx"); folders and names without one first.
    Ending,
}

/// Natural order: "File 2" before "File 10", capitals ignored.
pub fn natural_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    let (a, b) = (a.to_lowercase(), b.to_lowercase());
    let (mut ia, mut ib) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (ia.peek().copied(), ib.peek().copied()) {
            (None, None) => return std::cmp::Ordering::Equal,
            (None, _) => return std::cmp::Ordering::Less,
            (_, None) => return std::cmp::Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let take = |it: &mut std::iter::Peekable<std::str::Chars>| {
                    let mut n = String::new();
                    while let Some(c) = it.peek().copied().filter(|c| c.is_ascii_digit()) {
                        n.push(c);
                        it.next();
                    }
                    n.trim_start_matches('0').to_string()
                };
                let (na, nb) = (take(&mut ia), take(&mut ib));
                let ord = na.len().cmp(&nb.len()).then(na.cmp(&nb));
                if ord != std::cmp::Ordering::Equal {
                    return ord;
                }
            }
            (Some(x), Some(y)) => {
                if x != y {
                    return x.cmp(&y);
                }
                ia.next();
                ib.next();
            }
        }
    }
}

/// The same order as `natural_cmp`, worked out once per name: sorting many names compares these instead of
/// lowercasing both names at every comparison. Capitals are ignored (the whole name is lowercased first, as
/// there); a run of digits is one number, its leading zeros left out, so "007" and "7" are the same number.
#[derive(Clone, Debug)]
pub struct NaturalKey(Vec<Part>);

#[derive(Clone, Debug)]
enum Part {
    Char(char),
    /// A run of ASCII digits: its first digit (what it is compared by against a character that isn't a digit) and
    /// the digits without leading zeros.
    Number { first: char, digits: Box<str> },
}

impl NaturalKey {
    pub fn new(name: &str) -> NaturalKey {
        let lower = name.to_lowercase();
        let mut parts = Vec::with_capacity(lower.len());
        let mut chars = lower.chars().peekable();
        while let Some(c) = chars.next() {
            if c.is_ascii_digit() {
                let mut digits = String::new();
                digits.push(c);
                while let Some(d) = chars.next_if(|d| d.is_ascii_digit()) {
                    digits.push(d);
                }
                parts.push(Part::Number { first: c, digits: digits.trim_start_matches('0').into() });
            } else {
                parts.push(Part::Char(c));
            }
        }
        NaturalKey(parts)
    }
}

impl Ord for NaturalKey {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        use std::cmp::Ordering::Equal;
        let (mut a, mut b) = (self.0.iter(), other.0.iter());
        loop {
            let ord = match (a.next(), b.next()) {
                (None, None) => return Equal,
                (None, _) => return std::cmp::Ordering::Less,
                (_, None) => return std::cmp::Ordering::Greater,
                (Some(Part::Number { digits: x, .. }), Some(Part::Number { digits: y, .. })) => x.len().cmp(&y.len()).then_with(|| x.cmp(y)),
                // (A digit against something else: compared as characters, as `natural_cmp` does.)
                (Some(Part::Number { first, .. }), Some(Part::Char(c))) => first.cmp(c),
                (Some(Part::Char(c)), Some(Part::Number { first, .. })) => c.cmp(first),
                (Some(Part::Char(x)), Some(Part::Char(y))) => x.cmp(y),
            };
            if ord != Equal {
                return ord;
            }
        }
    }
}

impl PartialOrd for NaturalKey {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl PartialEq for NaturalKey {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == std::cmp::Ordering::Equal
    }
}

impl Eq for NaturalKey {}

/// Sorts by name, size, kind or date, folders first.
pub fn sort(entries: &mut [Entry], key: SortKey, ascending: bool) {
    sort_rated(entries, key, ascending, |_| 0)
}

/// The same, with each entry's rating (0 to 5) for sorting by rating. What is compared is worked out once per
/// entry (the name's `NaturalKey`, the kind's words, the rating), then the entries are put in that order.
pub fn sort_rated(entries: &mut [Entry], key: SortKey, ascending: bool, rating: impl Fn(&Entry) -> u8) {
    sort_with(entries, key, ascending, rating, |_| 0)
}

/// The same, also with when each entry was made (0: not known), for sorting by that.
pub fn sort_with(entries: &mut [Entry], key: SortKey, ascending: bool, rating: impl Fn(&Entry) -> u8, created: impl Fn(&Entry) -> u64) {
    let names: Vec<NaturalKey> = entries.iter().map(|e| NaturalKey::new(&e.name)).collect();
    let kinds: Vec<String> = if key == SortKey::Kind { entries.iter().map(|e| e.kind.label(&e.name)).collect() } else { Vec::new() };
    let ratings: Vec<u8> = if key == SortKey::Rating { entries.iter().map(&rating).collect() } else { Vec::new() };
    let made: Vec<u64> = if key == SortKey::Created { entries.iter().map(&created).collect() } else { Vec::new() };
    let endings: Vec<String> = if key == SortKey::Ending { entries.iter().map(|e| if e.is_dir { String::new() } else { ext_of(&e.name) }).collect() } else { Vec::new() };
    let mut order: Vec<usize> = (0..entries.len()).collect();
    // (A stable sort, as before: entries that compare the same keep their order.)
    order.sort_by(|&i, &j| {
        let (a, b) = (&entries[i], &entries[j]);
        b.is_dir.cmp(&a.is_dir).then_with(|| {
            let ord = match key {
                SortKey::Name => names[i].cmp(&names[j]),
                SortKey::Size => a.size.cmp(&b.size),
                SortKey::Kind => kinds[i].cmp(&kinds[j]),
                SortKey::Modified => a.modified.cmp(&b.modified),
                SortKey::Rating => ratings[i].cmp(&ratings[j]),
                SortKey::Created => made[i].cmp(&made[j]),
                SortKey::Ending => endings[i].cmp(&endings[j]),
            }
            .then_with(|| names[i].cmp(&names[j]));
            if ascending {
                ord
            } else {
                ord.reverse()
            }
        })
    });
    put_in_order(entries, order);
}

/// Moves `items[order[k]]` to place `k`, for every k, by swapping along each cycle.
fn put_in_order<T>(items: &mut [T], mut order: Vec<usize>) {
    for start in 0..order.len() {
        let mut at = start;
        while order[at] != start {
            let from = order[at];
            items.swap(at, from);
            order[at] = at;
            at = from;
        }
        order[at] = at;
    }
}

pub fn human_size(bytes: u64) -> String {
    // (In the page's language: French writes "Ko", "Mo"; the server's stay English.)
    const UNITS: [&str; 5] = [crate::words::tl("bytes"), crate::words::tl("KB"), crate::words::tl("MB"), crate::words::tl("GB"), crate::words::tl("TB")];
    if bytes < 1000 {
        return crate::words::tn(bytes, "1 byte", "{n} bytes");
    }
    let mut v = bytes as f64;
    let mut u = 0;
    while v >= 1000.0 && u < UNITS.len() - 1 {
        v /= 1000.0;
        u += 1;
    }
    if v >= 100.0 {
        format!("{v:.0} {}", crate::words::look(UNITS[u]))
    } else {
        format!("{v:.1} {}", crate::words::look(UNITS[u]))
    }
}

/// Seconds since 1970 (in the browser too, where the system clock is JavaScript's).
pub fn now() -> u64 {
    chrono::Utc::now().timestamp().max(0) as u64
}

/// "Today 14:02", "Yesterday 09:30", "3 Mar 2026" in the computer's own time zone (and in the page's
/// language: `words`).
pub fn human_time(secs: u64) -> String {
    use crate::words::{month_short, tf};
    use chrono::{Datelike, Local, TimeZone};
    if secs == 0 {
        return "—".into();
    }
    let Some(at) = Local.timestamp_opt(secs as i64, 0).single() else { return "—".into() };
    let today = Local::now().date_naive();
    let day = at.date_naive();
    let days = (today - day).num_days();
    let time = at.format("%H:%M").to_string();
    if days == 0 {
        tf("Today {time}", &[("time", &time)])
    } else if days == 1 {
        tf("Yesterday {time}", &[("time", &time)])
    } else if day.year() == today.year() {
        tf("{day} {month}, {time}", &[("day", &day.day()), ("month", &month_short(day.month())), ("time", &time)])
    } else {
        short_day(day)
    }
}

/// "3 Mar 2026", in the page's language.
fn short_day(d: chrono::NaiveDate) -> String {
    use chrono::Datelike;
    crate::words::tf("{day} {month} {year}", &[("day", &d.day()), ("month", &crate::words::month_short(d.month())), ("year", &d.year())])
}

pub fn full_time(secs: u64) -> String {
    use chrono::{Datelike, Local, TimeZone};
    Local
        .timestamp_opt(secs as i64, 0)
        .single()
        .map(|at| crate::words::tf("{day} {month} {year}, {time}", &[("day", &at.day()), ("month", &crate::words::month(at.month())), ("year", &at.year()), ("time", &at.format("%H:%M"))]))
        .unwrap_or_else(|| "—".into())
}

/// "3 Mar 2026" in the computer's own time zone; None for 0 (not known).
pub fn day_of(secs: u64) -> Option<String> {
    use chrono::{Local, TimeZone};
    if secs == 0 {
        return None;
    }
    Local.timestamp_opt(secs as i64, 0).single().map(|at| short_day(at.date_naive()))
}

/// A day kept as "2027-03-31", written "31 Mar 2027". It is a day, not a moment: no time zone moves it.
pub fn day_text(day: &str) -> String {
    chrono::NaiveDate::parse_from_str(day, "%Y-%m-%d").map(short_day).unwrap_or_else(|_| day.to_string())
}

/// A path inside the home folder, written with "/" (the key for stars, tags, notes and links).
pub fn rel(home: &Path, path: &Path) -> String {
    // (A sealed file is known by its name without the ending, everywhere.)
    #[cfg(not(target_arch = "wasm32"))]
    let shown = shown_path(path);
    #[cfg(not(target_arch = "wasm32"))]
    let path = shown.as_path();
    path.strip_prefix(home).unwrap_or(path).components().map(|c| c.as_os_str().to_string_lossy().to_string()).collect::<Vec<_>>().join("/")
}

pub fn abs(home: &Path, rel: &str) -> PathBuf {
    let mut p = home.to_path_buf();
    for part in rel.split('/').filter(|s| !s.is_empty() && *s != "." && *s != "..") {
        p.push(part);
    }
    p
}

/// The small badge after a name when the list shows no kind column: the ending in capitals ("MD", "PNG"),
/// at most four letters. None for folders, for names without an ending and for longer or odd endings.
pub fn kind_badge(name: &str, is_dir: bool) -> Option<String> {
    if is_dir {
        return None;
    }
    let ext = ext_of(name);
    let fits = !ext.is_empty() && ext.chars().count() <= 4 && ext.chars().all(|c| c.is_ascii_alphanumeric());
    fits.then(|| ext.to_uppercase())
}

/// Whether something changed in the last day (`modified` and `now` in seconds since 1970). A time a little
/// ahead of `now` (another clock) still counts; one far in the future doesn't.
pub fn changed_lately(modified: u64, now: u64) -> bool {
    const DAY: u64 = 24 * 60 * 60;
    modified != 0 && modified <= now + 5 * 60 && now.saturating_sub(modified) < DAY
}

/// The first lines of a text file are read from at most this many bytes, ...
pub const HEAD_BYTES: usize = 64 * 1024;
/// ... at most this many lines, ...
pub const HEAD_LINES: usize = 40;
/// ... each cut to this many characters.
pub const HEAD_LINE_CHARS: usize = 120;

/// The first lines of a file's start, for its small picture: tabs as spaces, each line cut short, none when
/// the bytes look like something other than text (a zero byte).
pub fn head_lines(bytes: &[u8]) -> Vec<String> {
    let bytes = &bytes[..bytes.len().min(HEAD_BYTES)];
    if bytes.contains(&0) {
        return Vec::new();
    }
    String::from_utf8_lossy(bytes)
        .lines()
        .take(HEAD_LINES)
        .map(|l| l.replace('\t', "    ").chars().filter(|c| !c.is_control()).take(HEAD_LINE_CHARS).collect())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Names made of odd pieces: digits with and without leading zeros, numbers too long for any integer,
    /// capitals, letters that lowercase to more than one character or depend on their neighbours, digits of other
    /// scripts, signs that sort before and after the digits, and nothing at all.
    fn odd_names(count: usize) -> Vec<String> {
        const PIECES: [&str; 40] = [
            "", "a", "A", "b", "Z", "z", "0", "00", "007", "7", "10", "9", "1", "01", "99999999999999999999999", "099999999999999999999999", "é", "É", "e\u{301}", "ß", "SS", "İ", "i", "Σ", "ς", "ΣΑΣ", "日本", "٣", "-", " ", "_", ".", "!", "~", "File", "file", "v1.2.10", "Ⅻ", "🙂", "\u{0}",
        ];
        let mut seed: u64 = 0x2545_f491_4f6c_dd1d;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        (0..count)
            .map(|_| {
                let n = (next() % 5) as usize;
                (0..n).map(|_| PIECES[(next() % PIECES.len() as u64) as usize]).collect::<String>()
            })
            .collect()
    }

    /// How entries were sorted before `NaturalKey`: the comparison worked out at every step.
    fn sorted_as_before(entries: &mut [Entry], key: SortKey, ascending: bool, rating: impl Fn(&Entry) -> u8) {
        entries.sort_by(|a, b| {
            b.is_dir.cmp(&a.is_dir).then_with(|| {
                let ord = match key {
                    SortKey::Name => natural_cmp(&a.name, &b.name),
                    SortKey::Size => a.size.cmp(&b.size),
                    SortKey::Kind => a.kind.label(&a.name).cmp(&b.kind.label(&b.name)),
                    SortKey::Modified => a.modified.cmp(&b.modified),
                    SortKey::Rating => rating(a).cmp(&rating(b)),
                    SortKey::Created => (a.size * 7 % 11).cmp(&(b.size * 7 % 11)),
                    SortKey::Ending => {
                        let end = |e: &Entry| if e.is_dir { String::new() } else { ext_of(&e.name) };
                        end(a).cmp(&end(b))
                    }
                }
                .then_with(|| natural_cmp(&a.name, &b.name));
                if ascending {
                    ord
                } else {
                    ord.reverse()
                }
            })
        });
    }

    #[test]
    fn natural_keys_order_as_natural_cmp() {
        let names = odd_names(1500);
        let keys: Vec<NaturalKey> = names.iter().map(|n| NaturalKey::new(n)).collect();
        for (i, a) in names.iter().enumerate() {
            for (j, b) in names.iter().enumerate() {
                assert_eq!(keys[i].cmp(&keys[j]), natural_cmp(a, b), "{a:?} against {b:?}");
            }
        }
        for (a, b) in [("File 2", "file 10"), ("007", "7"), ("a1", "a!"), ("a1", "aa"), ("x", "x0"), ("ΣΑΣ", "σας")] {
            assert_eq!(NaturalKey::new(a).cmp(&NaturalKey::new(b)), natural_cmp(a, b), "{a:?} against {b:?}");
        }
    }

    #[test]
    fn sorting_with_keys_gives_the_order_of_before() {
        let names = odd_names(3000);
        let ends = ["txt", "JPG", "pdf", "", "tar.gz", "Md"];
        let entries: Vec<Entry> = names
            .iter()
            .enumerate()
            .map(|(i, n)| {
                let name = if i % 3 == 0 { n.clone() } else { format!("{n}.{}", ends[i % ends.len()]) };
                let is_dir = i % 7 == 0;
                // (Few sizes and dates, so many entries tie and the names decide.)
                Entry { path: PathBuf::from(format!("/{i}")), kind: kind_of(&name, is_dir), name, is_dir, size: (i % 13) as u64, modified: (i % 5) as u64 }
            })
            .collect();
        let rating = |e: &Entry| (e.size % 6) as u8;
        for key in [SortKey::Name, SortKey::Size, SortKey::Kind, SortKey::Modified, SortKey::Rating, SortKey::Created, SortKey::Ending] {
            for ascending in [true, false] {
                let (mut now, mut before) = (entries.clone(), entries.clone());
                sort_with(&mut now, key, ascending, rating, |e| e.size * 7 % 11);
                sorted_as_before(&mut before, key, ascending, rating);
                let paths = |v: &[Entry]| v.iter().map(|e| e.path.clone()).collect::<Vec<_>>();
                assert_eq!(paths(&now), paths(&before), "{key:?}, ascending {ascending}");
            }
        }
    }

    #[test]
    fn putting_in_order_moves_each_to_its_place() {
        let mut seed: u64 = 99;
        for n in [0usize, 1, 2, 3, 10, 257] {
            let mut order: Vec<usize> = (0..n).collect();
            // A shuffle.
            for i in (1..n).rev() {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                order.swap(i, (seed >> 33) as usize % (i + 1));
            }
            let mut items: Vec<usize> = (0..n).map(|i| i * 10).collect();
            put_in_order(&mut items, order.clone());
            assert_eq!(items, order.iter().map(|i| i * 10).collect::<Vec<_>>());
        }
    }

    #[test]
    fn badges_are_short_endings_in_capitals() {
        assert_eq!(kind_badge("Notes.md", false).as_deref(), Some("MD"));
        assert_eq!(kind_badge("list.txt", false).as_deref(), Some("TXT"));
        assert_eq!(kind_badge("Photo.JPEG", false).as_deref(), Some("JPEG"));
        assert_eq!(kind_badge("backup.tar.gz", false).as_deref(), Some("GZ"));
        assert_eq!(kind_badge("Plans.md", true), None, "no badge for a folder");
        assert_eq!(kind_badge("README", false), None, "no ending, no badge");
        assert_eq!(kind_badge(".env", false), None, "a name that starts with a dot has no ending");
        assert_eq!(kind_badge("Book.numbers", false), None, "longer than four letters");
        assert_eq!(kind_badge("odd.a-b", false), None);
    }

    #[test]
    fn changed_lately_means_the_last_day() {
        let now = 2_000_000_000;
        assert!(changed_lately(now, now));
        assert!(changed_lately(now - 23 * 3600, now));
        assert!(!changed_lately(now - 25 * 3600, now));
        assert!(changed_lately(now + 60, now), "another clock a minute ahead");
        assert!(!changed_lately(now + 3 * 3600, now), "far in the future");
        assert!(!changed_lately(0, now), "a time not known");
    }

    #[test]
    fn first_lines_are_few_and_short() {
        let text: String = (0..100).map(|i| format!("line {i}\t{}\n", "x".repeat(300))).collect();
        let lines = head_lines(text.as_bytes());
        assert_eq!(lines.len(), HEAD_LINES);
        assert!(lines.iter().all(|l| l.chars().count() <= HEAD_LINE_CHARS));
        assert!(lines[0].starts_with("line 0    x"));
        assert!(head_lines(b"PK\x03\x04\x00\x00binary").is_empty(), "not text");
        assert_eq!(head_lines(b"a\r\nb\x1b[1m\n"), vec!["a".to_string(), "b[1m".to_string()]);
    }
}
