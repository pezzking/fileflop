//! The editors "Edit in …" knows (plan 002): the one place their names are written. Each entry is the folder
//! the admin puts the editor's web files in (`<data>/editors/<folder>/`), the name on screen, the prefix of
//! its messages (`<prefix>:ready`, `<prefix>:open`, …) and the endings it opens. Taking an editor out of
//! Fileflop is taking its line out here. The endings are the same as those the table of endings gives the
//! editor (`fileflop_shared::endings`, plan 042), which a test below holds; they are what each editor's own
//! list of files it opens says (read from the builds in the image), and two DeckCraft is handed as a `.pptx`
//! (plan 054): a `.pptm` under that name, an `.odp` made into one by LibreOffice first (`endings::Handed`).

use crate::editors::Editor;

pub const EDITORS: &[Editor] = &[
    Editor { folder: "wordcraft", name: "WordCraft", prefix: "wordcraft", endings: &["docx", "docm", "dotx", "dotm", "doc", "odt", "ott", "fodt", "rtf"] },
    Editor { folder: "gridcraft", name: "GridCraft", prefix: "gridcraft", endings: &["xlsx", "xlsm", "xlsb", "xls", "ods", "csv", "tsv"] },
    Editor { folder: "deckcraft", name: "DeckCraft", prefix: "deckcraft", endings: &["pptx", "potx", "ppsx", "ppt", "pot", "pps", "deckcraft", "pptm", "odp"] },
    Editor { folder: "pdfcraft", name: "PdfCraft", prefix: "pdfcraft", endings: &["pdf"] },
];

#[cfg(test)]
mod tests {
    use super::EDITORS;
    use fileflop_shared::endings;

    #[test]
    fn the_editors_open_what_the_table_of_endings_says() {
        for e in EDITORS {
            let mut mine: Vec<&str> = e.endings.to_vec();
            mine.sort();
            assert_eq!(mine, endings::of_editor(e.folder), "{}", e.name);
            // (Each ending opens in one editor only.)
            for x in e.endings {
                assert_eq!(EDITORS.iter().filter(|o| o.endings.contains(x)).count(), 1, ".{x}");
            }
        }
        // No ending names an editor that isn't here.
        for x in endings::ENDINGS.iter().filter_map(|x| x.editor) {
            assert!(EDITORS.iter().any(|e| e.folder == x), "{x}");
        }
    }
}
