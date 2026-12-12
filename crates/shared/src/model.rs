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
        "doc" | "docx" | "odt" | "rtf" | "pages" => Kind::Doc,
        "xls" | "xlsx" | "ods" | "numbers" => Kind::Sheet,
        "ppt" | "pptx" | "odp" | "key" => Kind::Slides,
        "txt" | "md" | "markdown" | "csv" | "tsv" | "log" | "ini" | "cfg" | "conf" | "env" | "srt" => Kind::Text,
        "rs" | "py" | "js" | "ts" | "jsx" | "tsx" | "html" | "htm" | "css" | "scss" | "json" | "yaml" | "yml" | "toml" | "xml" | "sh" | "bash" | "zsh"
        | "c" | "h" | "cpp" | "hpp" | "java" | "kt" | "go" | "rb" | "php" | "swift" | "sql" | "lua" | "cs" | "dart" | "gradle" | "bat" | "ps1" => Kind::Code,
        "zip" | "tar" | "gz" | "tgz" | "bz2" | "xz" | "7z" | "rar" | "jar" | "dmg" | "iso" => Kind::Archive,
        "stl" => Kind::Model3d,
        _ => Kind::Other,
    }
}

impl Kind {
    /// Short words for the "Type" column.
    pub fn label(self, name: &str) -> String {
        let ext = ext_of(name).to_uppercase();
        let with = |word: &str| if ext.is_empty() { word.to_string() } else { format!("{ext} {word}") };
        match self {
            Kind::Folder => "Folder".into(),
            Kind::Image | Kind::ImageExtra => with("picture"),
            Kind::Video => with("video"),
            Kind::Audio => with("sound"),
            Kind::Pdf => "PDF document".into(),
            Kind::Doc => with("document"),
            Kind::Sheet => with("spreadsheet"),
            Kind::Slides => with("slides"),
            Kind::Text => with("text"),
            Kind::Code => with("code"),
            Kind::Archive => with("archive"),
            Kind::Model3d => "3D model".into(),
            Kind::Other => {
                if ext.is_empty() {
                    "File".into()
                } else {
                    format!("{ext} file")
                }
            }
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
        let md = std::fs::metadata(path).ok()?;
        let name = path.file_name()?.to_string_lossy().to_string();
        let is_dir = md.is_dir();
        Some(Entry {
            path: path.to_path_buf(),
            kind: kind_of(&name, is_dir),
            name,
            is_dir,
            size: if is_dir { 0 } else { md.len() },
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
    out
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

/// Folders first, then by the chosen column.
pub fn sort(entries: &mut [Entry], key: SortKey, ascending: bool) {
    sort_rated(entries, key, ascending, |_| 0)
}

/// The same, with each entry's rating (0 to 5) for sorting by rating.
pub fn sort_rated(entries: &mut [Entry], key: SortKey, ascending: bool, rating: impl Fn(&Entry) -> u8) {
    entries.sort_by(|a, b| {
        b.is_dir.cmp(&a.is_dir).then_with(|| {
            let ord = match key {
                SortKey::Name => natural_cmp(&a.name, &b.name),
                SortKey::Size => a.size.cmp(&b.size),
                SortKey::Kind => a.kind.label(&a.name).cmp(&b.kind.label(&b.name)),
                SortKey::Modified => a.modified.cmp(&b.modified),
                SortKey::Rating => rating(a).cmp(&rating(b)),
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

pub fn human_size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["bytes", "KB", "MB", "GB", "TB"];
    if bytes < 1000 {
        return format!("{bytes} bytes");
    }
    let mut v = bytes as f64;
    let mut u = 0;
    while v >= 1000.0 && u < UNITS.len() - 1 {
        v /= 1000.0;
        u += 1;
    }
    if v >= 100.0 {
        format!("{v:.0} {}", UNITS[u])
    } else {
        format!("{v:.1} {}", UNITS[u])
    }
}

/// Seconds since 1970 (in the browser too, where the system clock is JavaScript's).
pub fn now() -> u64 {
    chrono::Utc::now().timestamp().max(0) as u64
}

/// "Today 14:02", "Yesterday 09:30", "3 Mar 2026" in the computer's own time zone.
pub fn human_time(secs: u64) -> String {
    use chrono::{Datelike, Local, TimeZone};
    if secs == 0 {
        return "—".into();
    }
    let Some(t) = Local.timestamp_opt(secs as i64, 0).single() else { return "—".into() };
    let today = Local::now().date_naive();
    let day = t.date_naive();
    let days = (today - day).num_days();
    if days == 0 {
        format!("Today {}", t.format("%H:%M"))
    } else if days == 1 {
        format!("Yesterday {}", t.format("%H:%M"))
    } else if day.year() == today.year() {
        t.format("%-d %b, %H:%M").to_string()
    } else {
        t.format("%-d %b %Y").to_string()
    }
}

pub fn full_time(secs: u64) -> String {
    use chrono::{Local, TimeZone};
    Local.timestamp_opt(secs as i64, 0).single().map(|t| t.format("%-d %B %Y, %H:%M").to_string()).unwrap_or_else(|| "—".into())
}

/// "3 Mar 2026" in the computer's own time zone; None for 0 (not known).
pub fn day_of(secs: u64) -> Option<String> {
    use chrono::{Local, TimeZone};
    if secs == 0 {
        return None;
    }
    Local.timestamp_opt(secs as i64, 0).single().map(|t| t.format("%-d %b %Y").to_string())
}

/// A day kept as "2027-03-31", written "31 Mar 2027". It is a day, not a moment: no time zone moves it.
pub fn day_text(day: &str) -> String {
    chrono::NaiveDate::parse_from_str(day, "%Y-%m-%d").map(|d| d.format("%-d %b %Y").to_string()).unwrap_or_else(|_| day.to_string())
}

/// A path inside the home folder, written with "/" (the key for stars, tags, notes and links).
pub fn rel(home: &Path, path: &Path) -> String {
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
