//! What each file ending is and what Fileflop can do with it (plan 042): its kind, how a picture of it is
//! made, how its words are read for search inside, which editor opens it, and whether a browser shows it in a
//! tab of its own. Thumbnails, the viewer, "Edit in …", search and the control panel all read this one table,
//! so they can't promise different things. The editors themselves stay in the server's `editor_names.rs`; a
//! test there holds the two together. A test here holds the table and `model::kind_of` together.

use crate::model::Kind;

/// How a picture of a file is made (its thumbnail and its big preview).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Picture {
    /// Drawn by Fileflop itself: everyday pictures, 3D models.
    Own,
    /// Pictures the built-in decoder can't read: vips, else ImageMagick.
    Rare,
    /// A still from the film: FFmpeg.
    Video,
    /// The first page: Ghostscript.
    Pdf,
    /// The first page: LibreOffice; else the small picture an office file carries inside.
    Office,
    /// The picture an Apple Pages, Numbers or Keynote file carries inside; else LibreOffice.
    Apple,
    /// No picture: its icon.
    None,
}

/// How the words inside a file are read for searching inside files.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Words {
    /// Read as it is: text and code.
    Plain,
    /// Ghostscript reads the text of a PDF.
    Pdf,
    /// Word, Excel, PowerPoint and OpenDocument files of today: zip files of XML, read by Fileflop.
    Zipped,
    /// Older or binary office files: LibreOffice makes them into the zipped kind first.
    Old,
    /// Not read (pictures, films, sound, archives, Apple's office files).
    None,
    /// An ending Fileflop doesn't know: read when the file looks like text.
    IfText,
}

/// One ending.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ending {
    /// Lower case, without the dot.
    pub ext: &'static str,
    pub kind: Kind,
    pub picture: Picture,
    pub words: Words,
    /// The folder of the editor that opens it (`editor_names.rs`), when one does. (Text and code have
    /// Fileflop's own "Edit" besides.)
    pub editor: Option<&'static str>,
    /// Looked at, it is shown as text, even when an editor opens it too (a table of values, `.csv`).
    pub as_text: bool,
    /// The type a browser is told when the file is opened in a tab of its own; `None`: sent as plain text
    /// (text and code read fine that way, anything else is a download's business).
    pub shown_as: Option<&'static str>,
}

/// What an ending Fileflop doesn't know is: words read when the file looks like text, nothing else.
pub const UNKNOWN: Ending = Ending { ext: "", kind: Kind::Other, picture: Picture::None, words: Words::IfText, editor: None, as_text: false, shown_as: None };

const fn e(ext: &'static str, kind: Kind, picture: Picture, words: Words, editor: Option<&'static str>, shown_as: Option<&'static str>) -> Ending {
    let as_text = matches!(kind, Kind::Text | Kind::Code);
    Ending { ext, kind, picture, words, editor, as_text, shown_as }
}

const WORD: Option<&str> = Some("wordcraft");
const GRID: Option<&str> = Some("gridcraft");
const DECK: Option<&str> = Some("deckcraft");
const PDF: Option<&str> = Some("pdfcraft");

use Kind as K;
use Picture as P;
use Words as W;

/// Every ending Fileflop knows, in the order of their names (a test keeps it so).
pub const ENDINGS: &[Ending] = &[
    e("3gp", K::Video, P::Video, W::None, None, None),
    e("7z", K::Archive, P::None, W::None, None, None),
    e("aac", K::Audio, P::None, W::None, None, Some("audio/mp4")),
    e("aiff", K::Audio, P::None, W::None, None, None),
    e("apk", K::Program, P::None, W::None, None, None),
    e("appimage", K::Program, P::None, W::None, None, None),
    e("appx", K::Program, P::None, W::None, None, None),
    e("arw", K::ImageExtra, P::Rare, W::None, None, None),
    e("avi", K::Video, P::Video, W::None, None, None),
    e("avif", K::ImageExtra, P::Rare, W::None, None, Some("image/avif")),
    e("bash", K::Code, P::None, W::Plain, None, None),
    e("bat", K::Code, P::None, W::Plain, None, None),
    e("bmp", K::Image, P::Own, W::None, None, Some("image/bmp")),
    e("bz2", K::Archive, P::None, W::None, None, None),
    e("c", K::Code, P::None, W::Plain, None, None),
    e("cfg", K::Text, P::None, W::Plain, None, None),
    e("com", K::Program, P::None, W::None, None, None),
    e("conf", K::Text, P::None, W::Plain, None, None),
    e("cpp", K::Code, P::None, W::Plain, None, None),
    e("cr2", K::ImageExtra, P::Rare, W::None, None, None),
    e("cs", K::Code, P::None, W::Plain, None, None),
    e("css", K::Code, P::None, W::Plain, None, None),
    // (A table of values: looked at as its text, edited in GridCraft.)
    e("csv", K::Text, P::None, W::Plain, GRID, None),
    e("dart", K::Code, P::None, W::Plain, None, None),
    e("deb", K::Program, P::None, W::None, None, None),
    // (What DeckCraft saves when the file it opened was an old `.ppt`: its own kind, opened by it again.)
    e("deckcraft", K::Slides, P::Office, W::None, DECK, None),
    e("dll", K::Program, P::None, W::None, None, None),
    e("dmg", K::Archive, P::None, W::None, None, None),
    e("dng", K::ImageExtra, P::Rare, W::None, None, None),
    e("doc", K::Doc, P::Office, W::Old, WORD, None),
    e("docm", K::Doc, P::Office, W::Zipped, WORD, None),
    e("docx", K::Doc, P::Office, W::Zipped, WORD, None),
    e("dotm", K::Doc, P::Office, W::Zipped, WORD, None),
    e("dotx", K::Doc, P::Office, W::Zipped, WORD, None),
    e("eml", K::Text, P::None, W::Plain, None, None),
    e("env", K::Text, P::None, W::Plain, None, None),
    e("exe", K::Program, P::None, W::None, None, None),
    e("exr", K::ImageExtra, P::Rare, W::None, None, None),
    e("flac", K::Audio, P::None, W::None, None, Some("audio/flac")),
    e("flv", K::Video, P::Video, W::None, None, None),
    e("fodt", K::Doc, P::Office, W::Old, WORD, None),
    e("geojson", K::Code, P::None, W::Plain, None, None),
    e("gif", K::Image, P::Own, W::None, None, Some("image/gif")),
    e("go", K::Code, P::None, W::Plain, None, None),
    e("gradle", K::Code, P::None, W::Plain, None, None),
    e("gz", K::Archive, P::None, W::None, None, None),
    e("h", K::Code, P::None, W::Plain, None, None),
    e("heic", K::ImageExtra, P::Rare, W::None, None, None),
    e("heif", K::ImageExtra, P::Rare, W::None, None, None),
    e("hpp", K::Code, P::None, W::Plain, None, None),
    e("htm", K::Code, P::None, W::Plain, None, None),
    e("html", K::Code, P::None, W::Plain, None, None),
    e("ico", K::Image, P::Own, W::None, None, Some("image/x-icon")),
    e("img", K::Archive, P::None, W::None, None, None),
    e("ini", K::Text, P::None, W::Plain, None, None),
    e("iso", K::Archive, P::None, W::None, None, None),
    e("jar", K::Program, P::None, W::None, None, None),
    e("java", K::Code, P::None, W::Plain, None, None),
    e("jp2", K::ImageExtra, P::Rare, W::None, None, None),
    e("jpeg", K::Image, P::Own, W::None, None, Some("image/jpeg")),
    e("jpg", K::Image, P::Own, W::None, None, Some("image/jpeg")),
    e("js", K::Code, P::None, W::Plain, None, None),
    e("json", K::Code, P::None, W::Plain, None, None),
    e("jsonl", K::Code, P::None, W::Plain, None, None),
    e("jsx", K::Code, P::None, W::Plain, None, None),
    e("key", K::Slides, P::Apple, W::None, None, None),
    e("kt", K::Code, P::None, W::Plain, None, None),
    e("log", K::Text, P::None, W::Plain, None, None),
    e("lua", K::Code, P::None, W::Plain, None, None),
    e("m4a", K::Audio, P::None, W::None, None, Some("audio/mp4")),
    e("m4v", K::Video, P::Video, W::None, None, Some("video/mp4")),
    e("markdown", K::Text, P::None, W::Plain, None, None),
    e("md", K::Text, P::None, W::Plain, None, None),
    e("mkv", K::Video, P::Video, W::None, None, None),
    e("mov", K::Video, P::Video, W::None, None, Some("video/quicktime")),
    e("mp3", K::Audio, P::None, W::None, None, Some("audio/mpeg")),
    e("mp4", K::Video, P::Video, W::None, None, Some("video/mp4")),
    e("mpeg", K::Video, P::Video, W::None, None, None),
    e("mpg", K::Video, P::Video, W::None, None, None),
    e("msi", K::Program, P::None, W::None, None, None),
    e("msix", K::Program, P::None, W::None, None, None),
    e("nef", K::ImageExtra, P::Rare, W::None, None, None),
    e("numbers", K::Sheet, P::Apple, W::None, None, None),
    e("odp", K::Slides, P::Office, W::Zipped, None, None),
    e("ods", K::Sheet, P::Office, W::Zipped, GRID, None),
    e("odt", K::Doc, P::Office, W::Zipped, WORD, None),
    e("ogg", K::Audio, P::None, W::None, None, Some("audio/ogg")),
    e("opus", K::Audio, P::None, W::None, None, Some("audio/ogg")),
    e("ott", K::Doc, P::Office, W::Zipped, WORD, None),
    e("pages", K::Doc, P::Apple, W::None, None, None),
    e("pdf", K::Pdf, P::Pdf, W::Pdf, PDF, Some("application/pdf")),
    e("php", K::Code, P::None, W::Plain, None, None),
    e("pkg", K::Program, P::None, W::None, None, None),
    e("png", K::Image, P::Own, W::None, None, Some("image/png")),
    e("pot", K::Slides, P::Office, W::Old, DECK, None),
    e("potx", K::Slides, P::Office, W::Zipped, DECK, None),
    e("pps", K::Slides, P::Office, W::Old, DECK, None),
    e("ppsx", K::Slides, P::Office, W::Zipped, DECK, None),
    e("ppt", K::Slides, P::Office, W::Old, DECK, None),
    e("pptm", K::Slides, P::Office, W::Zipped, None, None),
    e("pptx", K::Slides, P::Office, W::Zipped, DECK, None),
    e("ps1", K::Code, P::None, W::Plain, None, None),
    e("psd", K::ImageExtra, P::Rare, W::None, None, None),
    e("py", K::Code, P::None, W::Plain, None, None),
    e("rar", K::Archive, P::None, W::None, None, None),
    e("raw", K::ImageExtra, P::Rare, W::None, None, None),
    e("rb", K::Code, P::None, W::Plain, None, None),
    e("rpm", K::Program, P::None, W::None, None, None),
    e("rs", K::Code, P::None, W::Plain, None, None),
    e("rtf", K::Doc, P::Office, W::Old, WORD, None),
    e("scr", K::Program, P::None, W::None, None, None),
    e("scss", K::Code, P::None, W::Plain, None, None),
    e("sh", K::Code, P::None, W::Plain, None, None),
    e("sql", K::Code, P::None, W::Plain, None, None),
    e("srt", K::Text, P::None, W::Plain, None, None),
    e("stl", K::Model3d, P::Own, W::None, None, None),
    e("svg", K::ImageExtra, P::Rare, W::None, None, None),
    e("swift", K::Code, P::None, W::Plain, None, None),
    e("tar", K::Archive, P::None, W::None, None, None),
    e("tgz", K::Archive, P::None, W::None, None, None),
    e("tif", K::Image, P::Own, W::None, None, None),
    e("tiff", K::Image, P::Own, W::None, None, None),
    e("toml", K::Code, P::None, W::Plain, None, None),
    e("ts", K::Code, P::None, W::Plain, None, None),
    // (A table of values: looked at as its text, edited in GridCraft.)
    e("tsv", K::Text, P::None, W::Plain, GRID, None),
    e("tsx", K::Code, P::None, W::Plain, None, None),
    e("txt", K::Text, P::None, W::Plain, None, None),
    e("wav", K::Audio, P::None, W::None, None, Some("audio/wav")),
    e("webm", K::Video, P::Video, W::None, None, Some("video/webm")),
    e("webp", K::Image, P::Own, W::None, None, Some("image/webp")),
    e("wma", K::Audio, P::None, W::None, None, None),
    e("wmv", K::Video, P::Video, W::None, None, None),
    e("xls", K::Sheet, P::Office, W::Old, GRID, None),
    e("xlsb", K::Sheet, P::Office, W::Old, GRID, None),
    e("xlsm", K::Sheet, P::Office, W::Zipped, GRID, None),
    e("xlsx", K::Sheet, P::Office, W::Zipped, GRID, None),
    e("xml", K::Code, P::None, W::Plain, None, None),
    e("xz", K::Archive, P::None, W::None, None, None),
    e("yaml", K::Code, P::None, W::Plain, None, None),
    e("yml", K::Code, P::None, W::Plain, None, None),
    e("zip", K::Archive, P::None, W::None, None, None),
    e("zsh", K::Code, P::None, W::Plain, None, None),
];

/// The line of an ending (lower case, without the dot); `UNKNOWN` for one Fileflop doesn't know.
pub fn of_ext(ext: &str) -> Ending {
    match ENDINGS.binary_search_by(|x| x.ext.cmp(ext)) {
        Ok(i) => ENDINGS[i],
        Err(_) => UNKNOWN,
    }
}

/// The line of a file's ending, by its name.
pub fn of(name: &str) -> Ending {
    of_ext(&crate::model::ext_of(name))
}

/// The endings an editor opens, in the order of the table.
pub fn of_editor(folder: &str) -> Vec<&'static str> {
    ENDINGS.iter().filter(|x| x.editor == Some(folder)).map(|x| x.ext).collect()
}

/// The office files (documents, spreadsheets, slides) that no editor opens here.
pub fn office_without_editor() -> Vec<&'static str> {
    ENDINGS.iter().filter(|x| matches!(x.kind, Kind::Doc | Kind::Sheet | Kind::Slides) && x.editor.is_none()).map(|x| x.ext).collect()
}

/// The endings whose words only LibreOffice can read.
pub fn read_by_libreoffice() -> Vec<&'static str> {
    ENDINGS.iter().filter(|x| x.words == Words::Old).map(|x| x.ext).collect()
}

/// A list of endings for the page: ".a, .b and .c" (the "and" in the page's language).
pub fn listed(endings: &[&str]) -> String {
    let dotted: Vec<String> = endings.iter().map(|x| format!(".{x}")).collect();
    match dotted.split_last() {
        Some((last, rest)) if !rest.is_empty() => crate::words::tf("{list} and {last}", &[("list", &rest.join(", ")), ("last", last)]),
        _ => dotted.join(""),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::kind_of;

    #[test]
    fn the_table_is_in_order_and_names_each_ending_once() {
        for w in ENDINGS.windows(2) {
            assert!(w[0].ext < w[1].ext, "out of order or twice: {} then {}", w[0].ext, w[1].ext);
        }
        assert!(ENDINGS.iter().all(|x| !x.ext.is_empty() && x.ext == x.ext.to_lowercase() && !x.ext.starts_with('.')));
    }

    /// The endings `kind_of` names, read from its own text: so an ending added there and not here (or the
    /// other way round) is caught, whoever adds it.
    fn endings_kind_of_names() -> Vec<String> {
        let source = include_str!("model.rs");
        let start = source.find("pub fn kind_of(").expect("kind_of is in model.rs");
        let body = &source[start..];
        let body = &body[..body.find("\n}\n").expect("the end of kind_of")];
        // (Every quoted word in it is an ending.)
        body.split('"').skip(1).step_by(2).map(String::from).collect()
    }

    #[test]
    fn the_table_and_kind_of_agree_on_every_ending() {
        let named = endings_kind_of_names();
        assert!(named.len() > 100, "kind_of's endings were read ({})", named.len());
        for ext in &named {
            assert!(ENDINGS.iter().any(|x| x.ext == ext), ".{ext} has a kind in kind_of but no line in the table (endings.rs)");
        }
        for x in ENDINGS {
            assert_eq!(kind_of(&format!("a.{}", x.ext), false), x.kind, ".{}: the table and kind_of disagree", x.ext);
            assert!(named.iter().any(|n| n == x.ext), ".{} is in the table but kind_of doesn't name it", x.ext);
            assert_eq!(of(&format!("Some Name.{}", x.ext.to_uppercase())), *x);
        }
        assert_eq!(of("notes"), UNKNOWN);
        assert_eq!(of("a.unheard"), UNKNOWN);
        assert_eq!(kind_of("a.unheard", false), Kind::Other);
    }

    #[test]
    fn each_line_says_what_fits_its_kind() {
        for x in ENDINGS {
            let fits = match x.kind {
                Kind::Image | Kind::Model3d => x.picture == Picture::Own,
                Kind::ImageExtra => x.picture == Picture::Rare,
                Kind::Video => x.picture == Picture::Video,
                Kind::Pdf => x.picture == Picture::Pdf && x.words == Words::Pdf,
                Kind::Doc | Kind::Sheet | Kind::Slides => matches!(x.picture, Picture::Office | Picture::Apple) && matches!(x.words, Words::Zipped | Words::Old | Words::None),
                Kind::Text | Kind::Code => x.picture == Picture::None && x.words == Words::Plain && x.as_text && x.shown_as.is_none(),
                _ => x.picture == Picture::None && x.words == Words::None,
            };
            assert!(fits, ".{} doesn't fit its kind {:?}: {x:?}", x.ext, x.kind);
            // An ending looked at as text, or with an editor, is never left without a kind.
            assert!(x.kind != Kind::Other && x.kind != Kind::Folder, ".{}", x.ext);
            // A browser is told only what can't run anything in the page: no HTML, no SVG, no scripts.
            if let Some(t) = x.shown_as {
                assert!(["image/", "video/", "audio/"].iter().any(|p| t.starts_with(p)) && !t.contains("svg") || t == "application/pdf", ".{}: {t}", x.ext);
            }
            // Only an Apple file carries its picture the Apple way.
            assert_eq!(x.picture == Picture::Apple, matches!(x.ext, "pages" | "numbers" | "key"), ".{}", x.ext);
        }
    }

    #[test]
    fn what_is_found_out_about_the_office_endings_holds() {
        // What the four editors in the image open (their own lists, plan 042), and that CSV stays text.
        assert_eq!(of_editor("wordcraft"), ["doc", "docm", "docx", "dotm", "dotx", "fodt", "odt", "ott", "rtf"]);
        assert_eq!(of_editor("gridcraft"), ["csv", "ods", "tsv", "xls", "xlsb", "xlsm", "xlsx"]);
        assert_eq!(of_editor("deckcraft"), ["deckcraft", "pot", "potx", "pps", "ppsx", "ppt", "pptx"]);
        assert_eq!(of_editor("pdfcraft"), ["pdf"]);
        assert!(of("prices.csv").as_text && of("prices.csv").editor == Some("gridcraft"));
        assert_eq!(office_without_editor(), ["key", "numbers", "odp", "pages", "pptm"]);
        assert_eq!(listed(&read_by_libreoffice()), ".doc, .fodt, .pot, .pps, .ppt, .rtf, .xls and .xlsb");
        assert_eq!(listed(&["a"]), ".a");
        assert_eq!(ENDINGS.iter().filter(|x| x.shown_as.is_some()).count(), 20, "the twenty a browser shows itself");
        assert_eq!(listed(&[]), "");
    }

    /// Search never reads inside programs, archives, pictures, sound, film or 3D models: only their names are found.
    #[test]
    fn nothing_is_read_inside_binary_files() {
        for x in ENDINGS {
            if matches!(x.kind, Kind::Program | Kind::Archive | Kind::Image | Kind::ImageExtra | Kind::Video | Kind::Audio | Kind::Model3d) {
                assert!(x.words == Words::None, ".{} would be read for words", x.ext);
            }
        }
        for ext in ["exe", "msi", "dll", "dmg", "iso", "apk", "deb", "rpm", "zip", "7z", "jar"] {
            assert!(of(&format!("a.{ext}")).words == Words::None, ".{ext}");
        }
    }
}
