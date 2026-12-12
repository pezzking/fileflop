//! The editors "Edit in …" knows (plan 002): the one place their names are written. Each entry is the folder
//! the admin puts the editor's web files in (`<data>/editors/<folder>/`), the name on screen, the prefix of
//! its messages (`<prefix>:ready`, `<prefix>:open`, …) and the endings it opens. Taking an editor out of
//! Fileflop is taking its line out here.

use crate::editors::Editor;

pub const EDITORS: &[Editor] = &[
    Editor { folder: "wordcraft", name: "WordCraft", prefix: "wordcraft", endings: &["docx", "odt", "rtf"] },
    Editor { folder: "gridcraft", name: "GridCraft", prefix: "gridcraft", endings: &["xlsx", "xlsm", "xlsb", "ods", "csv", "tsv"] },
    Editor { folder: "deckcraft", name: "DeckCraft", prefix: "deckcraft", endings: &["pptx", "potx", "ppsx", "ppt", "pot", "pps"] },
    Editor { folder: "pdfcraft", name: "PdfCraft", prefix: "pdfcraft", endings: &["pdf"] },
];
