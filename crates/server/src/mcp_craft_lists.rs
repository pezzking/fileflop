//! What agents may use of each craft (plan 061): the tools offered, with the arguments each may be given, and
//! those closed on purpose, with why. This is the wall between an agent and everybody's files: a craft runs as
//! the same user as Fileflop, so a tool that takes a file's path could read or write any of them.
//!
//! - A tool that isn't in `offered` is refused, also one a craft gets later. So is an argument that isn't named
//!   here: Fileflop names the document itself, and no argument that takes a file, a folder or a picture from a
//!   file is in these lists.
//! - `Plain` arguments (numbers, names, ranges) are refused when they look like a path; `Text` arguments are
//!   what goes into the document (words, a cell's value, a formula) and may say anything.
//! - GridCraft has no walls of its own (the others are started with folders they may not leave), so its list is
//!   the strictest and its tool that runs any command is closed. WordCraft's and DeckCraft's is offered for the
//!   commands named here only.
//!
//! The crafts' own lists of tools are kept in `crates/server/tests/crafts/`; a test below fails when one of them
//! names a tool that is in neither list. Reading a new version's list and choosing is part of taking it in.

/// What may be in an argument.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    /// Numbers, choices, names, ranges, colours, addresses of links: nothing that looks like a path.
    Plain,
    /// Text for the document itself: anything.
    Text,
}
use Kind::{Plain, Text};

type ArgList = &'static [(&'static str, Kind)];

/// A tool, or a command of a craft's tool that runs commands.
pub struct Offered {
    pub name: &'static str,
    /// It changes the document (what only moves the caret or the selection doesn't).
    pub changes: bool,
    pub args: ArgList,
}

const fn read(name: &'static str, args: ArgList) -> Offered {
    Offered { name, changes: false, args }
}
const fn change(name: &'static str, args: ArgList) -> Offered {
    Offered { name, changes: true, args }
}

pub struct Craft {
    /// As in `editor_names.rs`; the program is `<folder>-cli`.
    pub folder: &'static str,
    pub offered: &'static [Offered],
    /// The tool that runs a command by its id (`command`, `params`), and the only ids it runs here.
    pub runs: Option<&'static str>,
    pub commands: &'static [Offered],
    /// Closed on purpose: why, and which.
    pub closed: &'static [(&'static str, &'static [&'static str])],
    /// The endings it saves as what they are. Others can only be read.
    pub saves: &'static [&'static str],
}

impl Craft {
    pub fn tool(&self, name: &str) -> Option<&'static Offered> {
        self.offered.iter().find(|t| t.name == name)
    }
    pub fn command(&self, id: &str) -> Option<&'static Offered> {
        self.commands.iter().find(|t| t.name == id)
    }
    /// Why a tool is closed, when it is one we know.
    pub fn why_closed(&self, name: &str) -> Option<&'static str> {
        self.closed.iter().find(|(_, names)| names.contains(&name)).map(|(why, _)| *why)
    }
}

const FILES: &str = "it opens, saves or reads files, and Fileflop does that itself";
const ANY_COMMAND: &str = "it runs any command, also those that open and save files";
const WINDOW: &str = "it is for the program's window, and there is none here";
const NEW: &str = "it makes or opens other documents";
const SCRIPTS: &str = "it runs or changes scripts";
const SIGNING: &str = "it signs or protects the document";
const PRINTING: &str = "it is for printing";
const OCR: &str = "it starts another program to read pictures";
const NOT_YET: &str = "it isn't offered to agents yet";

pub const CRAFTS: &[Craft] = &[WORDCRAFT, GRIDCRAFT, DECKCRAFT, PDFCRAFT];

const EXTEND: ArgList = &[("extend", Plain)];
const VALUE: ArgList = &[("value", Plain)];

const WORDCRAFT: Craft = Craft {
    folder: "wordcraft",
    offered: &[
        read("get_text", &[]),
        read("inspect_document", &[]),
        read("render_page", &[("page", Plain), ("scale", Plain)]),
        read("select_text", &[("text", Text), ("occurrence", Plain)]),
        change("type_text", &[("text", Text), ("paragraphs", Plain)]),
        change("insert_table", &[("values", Text), ("header", Plain), ("style", Plain)]),
    ],
    runs: Some("execute"),
    commands: &[
        // The caret and the selection.
        read("caret.left", EXTEND),
        read("caret.right", EXTEND),
        read("caret.up", EXTEND),
        read("caret.down", EXTEND),
        read("caret.home", EXTEND),
        read("caret.end", EXTEND),
        read("caret.paraUp", EXTEND),
        read("caret.paraDown", EXTEND),
        read("caret.docStart", EXTEND),
        read("caret.docEnd", EXTEND),
        // (Back from a header or footer into the main text: making one leaves the caret in it.)
        read("insert.closeHeader", &[]),
        read("select.all", &[]),
        read("select.word", &[]),
        read("select.sentence", &[]),
        read("select.paragraph", &[]),
        read("select.collapse", &[("end", Plain)]),
        read("table.selectTable", &[]),
        read("table.selectRow", &[]),
        read("table.selectColumn", &[]),
        read("table.selectCell", &[]),
        // Looking.
        read("styles.list", &[]),
        read("format.state", &[]),
        read("review.comments", &[]),
        read("review.changes", &[]),
        read("review.wordCount", &[]),
        read("references.notes", &[]),
        // Text.
        change("text.newParagraph", &[]),
        change("text.lineBreak", &[]),
        change("text.pageBreak", &[]),
        change("text.backspace", &[]),
        change("text.delete", &[]),
        change("edit.undo", &[]),
        change("edit.redo", &[]),
        change("edit.replaceAll", &[("text", Text), ("with", Text), ("matchCase", Plain), ("wholeWord", Plain)]),
        // How it looks.
        change("format.bold", VALUE),
        change("format.italic", VALUE),
        change("format.underline", VALUE),
        change("format.strikethrough", VALUE),
        change("format.subscript", &[]),
        change("format.superscript", &[]),
        change("format.font", &[("name", Plain)]),
        change("format.size", &[("size", Plain)]),
        change("format.color", &[("color", Plain)]),
        change("format.highlight", &[("color", Plain)]),
        change("format.clear", &[]),
        change("para.style", &[("style", Plain)]),
        change("para.normal", &[]),
        change("para.heading1", &[]),
        change("para.heading2", &[]),
        change("para.heading3", &[]),
        change("para.align", VALUE),
        change("para.bullets", &[("kind", Plain), ("off", Plain)]),
        change("para.numbering", &[("kind", Plain), ("off", Plain)]),
        change("para.indent", &[]),
        change("para.outdent", &[]),
        change("para.lineSpacing", &[("value", Plain), ("atLeast", Plain), ("exactly", Plain)]),
        change("para.spacing", &[("before", Plain), ("after", Plain)]),
        change("para.pageBreakBefore", VALUE),
        // What is put in.
        change("insert.link", &[("url", Plain), ("text", Text)]),
        change("insert.removeLink", &[]),
        change("insert.header", &[("text", Text), ("preset", Plain)]),
        change("insert.footer", &[("text", Text), ("preset", Plain)]),
        change("insert.pageNumber", &[("position", Plain), ("align", Plain), ("format", Plain)]),
        change("references.toc", &[("levels", Plain), ("title", Text)]),
        change("references.updateToc", &[]),
        change("references.footnote", &[("text", Text)]),
        // Tables (where the caret is).
        change("table.insertRowAbove", &[]),
        change("table.insertRowBelow", &[]),
        change("table.insertColumnLeft", &[]),
        change("table.insertColumnRight", &[]),
        change("table.deleteRow", &[]),
        change("table.deleteColumn", &[]),
        change("table.deleteTable", &[]),
        change("table.merge", &[]),
        change("table.style", &[("style", Plain)]),
        change("table.shading", &[("color", Plain)]),
        // Comments and tracked changes.
        change("review.newComment", &[("text", Text)]),
        change("review.reply", &[("id", Plain), ("text", Text)]),
        change("review.resolveComment", &[("id", Plain)]),
        change("review.deleteComment", &[("id", Plain)]),
        change("review.trackChanges", VALUE),
        change("review.acceptAll", &[]),
        change("review.rejectAll", &[]),
        // The page.
        change("layout.orientation", VALUE),
        change("layout.size", &[("name", Plain)]),
        change("layout.margins", &[("preset", Plain), ("top", Plain), ("bottom", Plain), ("left", Plain), ("right", Plain)]),
    ],
    closed: &[
        (FILES, &["open_document", "save_document", "agent_folders"]),
        (NEW, &["new_document", "list_documents"]),
        (ANY_COMMAND, &["batch"]),
        (WINDOW, &["screenshot", "click", "key", "ui_inspect"]),
        ("document_tools lists the commands that are offered", &["list_commands", "parity"]),
    ],
    saves: &["docx", "docm", "dotx", "dotm", "odt", "ott", "fodt", "rtf"],
};

const GRIDCRAFT: Craft = Craft {
    folder: "gridcraft",
    offered: &[
        read("inspect_workbook", &[]),
        read("read_range", &[("range", Plain), ("sheet", Plain), ("formulas", Plain), ("formatted", Plain)]),
        read("get_cell", &[("cell", Plain)]),
        read("evaluate_formula", &[("formula", Text), ("cell", Plain)]),
        read("list_functions", &[("search", Plain), ("category", Plain)]),
        read("select", &[("range", Plain), ("active", Plain)]),
        change("write_range", &[("range", Plain), ("values", Text), ("parse", Plain)]),
        change("set_cell", &[("cell", Plain), ("input", Text)]),
        change(
            "format_range",
            &[
                ("range", Plain),
                ("bold", Plain),
                ("italic", Plain),
                ("underline", Plain),
                ("fontName", Plain),
                ("fontSize", Plain),
                ("fontColor", Plain),
                ("fillColor", Plain),
                ("numberFormat", Plain),
                ("horizontalAlign", Plain),
                ("wrapText", Plain),
                ("borders", Plain),
            ],
        ),
        change("insert_chart", &[("range", Plain), ("type", Plain), ("subtype", Plain), ("title", Text), ("at", Plain)]),
        change("create_table", &[("range", Plain), ("name", Plain), ("header", Plain), ("style", Plain)]),
        change("sort_range", &[("range", Plain), ("keys", Plain), ("header", Plain)]),
        change("filter", &[("column", Plain), ("range", Plain), ("values", Text), ("custom", Text), ("top", Plain), ("blanks", Plain), ("clear", Plain)]),
        change("undo", &[("steps", Plain)]),
        change("redo", &[("steps", Plain)]),
    ],
    runs: None,
    commands: &[],
    closed: &[
        (FILES, &["open_workbook", "save_workbook"]),
        (NEW, &["new_workbook"]),
        (ANY_COMMAND, &["execute_command"]),
        ("the tool that runs commands is closed", &["list_commands"]),
        (WINDOW, &["screenshot", "list_windows"]),
    ],
    // (.xls, .xlsb and .ods can only be opened. .csv and .tsv come back other than they were: 007 as 7, dates and
    // numbers written another way; as text, edit_file changes them exactly.)
    saves: &["xlsx", "xlsm"],
};

const DECKCRAFT: Craft = Craft {
    folder: "deckcraft",
    offered: &[
        read("inspect_document", &[]),
        read("inspect_slide", &[("index", Plain)]),
        read("render_slide", &[("slide", Plain), ("scale", Plain)]),
        read("go_to_slide", &[("index", Plain)]),
        read("select", &[("ids", Plain)]),
        change("add_slide", &[("layout", Plain), ("title", Text), ("body", Text)]),
        change("add_shape", &[("preset", Plain), ("text", Text), ("fill", Plain), ("line", Plain), ("x", Plain), ("y", Plain), ("w", Plain), ("h", Plain)]),
        change("add_text_box", &[("text", Text), ("size", Plain), ("color", Plain), ("align", Plain), ("x", Plain), ("y", Plain), ("w", Plain), ("h", Plain)]),
        change("set_text", &[("id", Plain), ("text", Text)]),
        change("insert_table", &[("rows", Plain), ("cols", Plain), ("data", Text), ("x", Plain), ("y", Plain), ("w", Plain), ("h", Plain)]),
        change(
            "insert_chart",
            &[("type", Plain), ("title", Text), ("categories", Text), ("series", Text), ("x", Plain), ("y", Plain), ("w", Plain), ("h", Plain)],
        ),
        change("type_text", &[("text", Text)]),
    ],
    runs: Some("run_command"),
    commands: &[
        // Looking.
        read("design.themes", &[]),
        read("shape.presets", &[]),
        read("shape.inspect", &[("id", Plain)]),
        read("text.get", &[("id", Plain)]),
        read("text.find", &[("text", Text), ("matchCase", Plain), ("wholeWords", Plain)]),
        read("format.state", &[]),
        // Slides.
        change("slide.duplicate", &[("index", Plain)]),
        change("slide.delete", &[("index", Plain)]),
        change("slide.move", &[("from", Plain), ("to", Plain)]),
        change("slide.layout", &[("layout", Plain), ("index", Plain)]),
        change("slide.notes", &[("text", Text), ("index", Plain)]),
        change("slide.hide", &[("index", Plain), ("hidden", Plain)]),
        change("slide.rename", &[("name", Text), ("index", Plain)]),
        // Shapes.
        change("edit.undo", &[]),
        change("edit.redo", &[]),
        change("edit.delete", &[("ids", Plain)]),
        change("edit.duplicate", &[("ids", Plain)]),
        change("shape.setBounds", &[("ids", Plain), ("x", Plain), ("y", Plain), ("w", Plain), ("h", Plain)]),
        change("shape.rotate", &[("ids", Plain), ("deg", Plain), ("by", Plain)]),
        change("shape.fill", &[("ids", Plain), ("color", Plain), ("none", Plain)]),
        change("shape.line", &[("ids", Plain), ("color", Plain), ("none", Plain), ("width", Plain), ("dash", Plain)]),
        change("shape.altText", &[("ids", Plain), ("text", Text), ("decorative", Plain)]),
        // Text.
        change("text.set", &[("id", Plain), ("text", Text), ("cell", Plain)]),
        change("text.replace", &[("text", Text), ("with", Text), ("matchCase", Plain), ("wholeWords", Plain)]),
        change("format.bold", &[("on", Plain)]),
        change("format.italic", &[("on", Plain)]),
        change("format.underline", &[("on", Plain)]),
        change("format.font", &[("family", Plain)]),
        change("format.size", &[("size", Plain)]),
        change("format.color", &[("color", Plain)]),
        change("format.align", &[("align", Plain)]),
        change("format.bullets", &[("on", Plain)]),
        change("format.numbering", &[("on", Plain), ("scheme", Plain)]),
        // Tables.
        change("table.insertRowAbove", &[("row", Plain), ("id", Plain)]),
        change("table.insertRowBelow", &[("row", Plain), ("id", Plain)]),
        change("table.insertColumnLeft", &[("col", Plain), ("id", Plain)]),
        change("table.insertColumnRight", &[("col", Plain), ("id", Plain)]),
        change("table.deleteRow", &[("row", Plain), ("id", Plain)]),
        change("table.deleteColumn", &[("col", Plain), ("id", Plain)]),
        change("table.style", &[("style", Plain), ("id", Plain)]),
        // The whole.
        change("design.theme", &[("name", Plain)]),
        change("design.headerFooter", &[("slideNumber", Plain), ("footer", Plain), ("footerText", Text), ("all", Plain)]),
    ],
    closed: &[
        (FILES, &["open_presentation", "save_presentation", "export", "insert_picture"]),
        (NEW, &["new_presentation"]),
        (ANY_COMMAND, &["batch", "call_app"]),
        (WINDOW, &["screenshot", "pointer", "select_tool", "key"]),
        ("document_tools lists the commands that are offered", &["list_commands"]),
    ],
    // (Under the name of an older .ppt or a .pptm it writes its own kind of file; an .odp it doesn't open.)
    saves: &["pptx", "potx", "ppsx", "deckcraft"],
};

const PAGE: ArgList = &[("page", Plain)];
const PAGES: ArgList = &[("pages", Plain)];

const PDFCRAFT: Craft = Craft {
    folder: "pdfcraft",
    offered: &[
        read("doc_info", &[]),
        read("page_render", &[("page", Plain), ("dpi", Plain)]),
        read("render_preview", &[("page", Plain), ("max_side", Plain)]),
        read("text_extract", &[("pages", Plain), ("rect", Plain)]),
        read("text_find", &[("query", Text), ("start_page", Plain), ("limit", Plain), ("skip", Plain)]),
        read("text_word_count", PAGES),
        read("text_paragraphs", PAGE),
        read("text_lines", PAGE),
        read("content_list", &[]),
        read("page_images", PAGE),
        read("bookmark_list", &[("limit", Plain), ("offset", Plain)]),
        read("form_fields", &[]),
        read("link_list", &[]),
        read("comment_list", PAGE),
        change("text_replace", &[("find", Text), ("replace", Text), ("all", Plain), ("case_sensitive", Plain), ("whole_words", Plain), ("pages", Plain)]),
        change(
            "text_edit",
            &[
                ("page", Plain),
                ("paragraph", Plain),
                ("line", Plain),
                ("text", Text),
                ("bold", Plain),
                ("italic", Plain),
                ("underline", Plain),
                ("size", Plain),
                ("color", Plain),
                ("align", Plain),
                ("dx", Plain),
                ("dy", Plain),
                ("width", Plain),
            ],
        ),
        change(
            "page_add_text",
            &[("page", Plain), ("text", Text), ("at", Plain), ("rect", Plain), ("width", Plain), ("size", Plain), ("color", Plain), ("bold", Plain), ("italic", Plain), ("align", Plain)],
        ),
        change("content_delete", &[("page", Plain), ("index", Plain)]),
        change("page_rotate", &[("degrees", Plain), ("pages", Plain)]),
        change("page_delete", PAGES),
        change("page_move", &[("pages", Plain), ("to", Plain)]),
        change("page_reverse", PAGES),
        change("page_insert_blank", &[("at", Plain), ("width", Plain), ("height", Plain)]),
        change("page_duplicate", &[("pages", Plain), ("at", Plain)]),
        change("page_number", &[("from", Plain), ("to", Plain), ("style", Plain), ("prefix", Text), ("start", Plain)]),
        change("bookmark_add", &[("title", Text), ("page", Plain), ("parent", Plain), ("position", Plain)]),
        change("bookmark_rename", &[("path", Plain), ("title", Text)]),
        change("bookmark_delete", &[("path", Plain)]),
        change("form_fill", &[("values", Text)]),
        change("form_reset", &[("fields", Text)]),
        change("link_add", &[("page", Plain), ("rect", Plain), ("url", Plain), ("to_page", Plain), ("visible", Plain), ("color", Plain), ("width", Plain)]),
        change("link_delete", &[("page", Plain), ("index", Plain)]),
        change(
            "comment_add",
            &[
                ("page", Plain),
                ("type", Plain),
                ("contents", Text),
                ("author", Text),
                ("find", Text),
                ("all", Plain),
                ("at", Plain),
                ("rect", Plain),
                ("from", Plain),
                ("to", Plain),
                ("color", Plain),
                ("opacity", Plain),
            ],
        ),
        change("comment_edit", &[("page", Plain), ("index", Plain), ("id", Plain), ("contents", Text), ("color", Plain)]),
        change("comment_reply", &[("page", Plain), ("index", Plain), ("id", Plain), ("text", Text), ("author", Text)]),
        change("comment_delete", &[("page", Plain), ("index", Plain), ("id", Plain)]),
        change("doc_set_info", &[("key", Plain), ("value", Text)]),
        change(
            "doc_header_footer",
            &[
                ("header_left", Text),
                ("header_center", Text),
                ("header_right", Text),
                ("footer_left", Text),
                ("footer_center", Text),
                ("footer_right", Text),
                ("font", Plain),
                ("font_size", Plain),
                ("color", Plain),
                ("pages", Plain),
                ("start_number", Plain),
                ("replace", Plain),
                ("shrink", Plain),
            ],
        ),
        change("doc_watermark", &[("text", Text), ("color", Plain), ("font_size", Plain), ("opacity", Plain), ("rotation", Plain), ("behind", Plain), ("pages", Plain), ("replace", Plain)]),
        change("doc_remove_marks", &[("kind", Plain)]),
        change("doc_flatten", &[("comments", Plain), ("fields", Plain)]),
        change("redact_mark", &[("find", Text), ("page", Plain), ("pages", Plain), ("rect", Plain), ("case_sensitive", Plain), ("whole_words", Plain), ("whole_pages", Plain)]),
        change("redact_apply", PAGES),
        change("redact_clear", &[]),
        change("edit_undo", &[]),
        change("edit_redo", &[]),
    ],
    runs: None,
    commands: &[],
    closed: &[
        (
            FILES,
            &[
                "doc_bates_multi",
                "doc_batch",
                "attachment_add",
                "doc_open",
                "doc_close",
                "doc_save",
                "doc_rename",
                "page_insert_file",
                "page_extract",
                "page_replace",
                "page_add_image",
                "doc_combine",
                "doc_split",
                "bookmark_export",
                "bookmark_import",
                "stamp_custom",
                "model_add",
                "form_set_image",
                "form_merge_data",
                "doc_export_data",
                "doc_import_data",
                "doc_export_images",
                "doc_export_all_images",
                "doc_export_office",
                "doc_export_text",
                "doc_reduce",
                "doc_background",
                "comments_summarize",
                "measure_export",
                "accessibility_report",
                "accessibility_review_record",
                "accessibility_review_save",
                "accessibility_review_load",
                "accessibility_review_html",
                "content_update",
                "fill_sign_add",
                "image_edit",
                "image_save",
                "text_font_files",
                "text_font_import",
                "link_open",
                "action_list",
                "action_run",
            ],
        ),
        (
            NEW,
            &[
                "doc_create",
                "doc_create_multiple",
                "doc_list",
                "doc_open_revision",
                "doc_compare",
                "doc_compare_report",
                "doc_compare_mark",
                "bookmark_copy",
                "content_copy",
            ],
        ),
        (ANY_COMMAND, &["command_run", "command_batch", "command_list"]),
        (
            SCRIPTS,
            &[
                "link_run_javascript",
                "js_run",
                "js_event",
                "js_page",
                "js_advance",
                "js_document_scripts",
                "js_set_document_script",
                "js_enabled",
                "form_set_script",
                "form_set_actions",
                "form_actions",
                "form_focus",
                "form_set_props",
                "text_script",
            ],
        ),
        (SIGNING, &["sign_list", "sign_id_create", "sign_windows_ids", "sign_keychain_ids", "sign_document", "sign_trust", "doc_protect", "doc_unprotect"]),
        (PRINTING, &["printers", "print_color_profiles", "printer_options", "printer_papers", "doc_print", "print_readiness", "doc_printer_marks"]),
        (OCR, &["ocr_recognize", "ocr_words", "ocr_review_apply", "ocr_dictionary", "ocr_recognize_files", "ocr_status"]),
        (
            NOT_YET,
            &[
                "doc_fix_hairlines",
                "attachment_delete",
                "attachment_edit",
                "doc_convert_colours",
                "model_render",
                "object_list",
                "object_move",
                "object_copy",
                "object_paste",
                "page_enhance_camera",
                "page_enhance_scan",
                "bookmark_move",
                "bookmark_set_page",
                "bookmark_set_style",
                "bookmark_from_structure",
                "bookmark_suggest",
                "bookmark_from_text_styles",
                "text_styles",
                "form_add_field",
                "form_add_field_table",
                "form_tab_order",
                "form_calculation_order",
                "form_delete_field",
                "form_detect_fields",
                "doc_hidden_info",
                "doc_remove_hidden",
                "doc_audit_redactions",
                "link_edit",
                "links_from_urls",
                "links_remove",
                "measure_distance",
                "measure_perimeter",
                "measure_area",
                "measure_info",
                "measure_list",
                "measure_scale",
                "measure_snap",
                "comment_set_status",
                "comment_mark",
                "comment_lock",
                "comment_image_preview",
                "comment_popup",
                "comments_hide",
                "comments_copy",
                "comments_paste",
                "layer_set",
                "view_reading_colors",
                "page_templates",
                "page_template_spawn",
                "page_template_set_hidden",
                "page_transition_set",
                "page_set_box",
                "doc_backdrops",
                "accessibility_autotag_preview",
                "accessibility_autotag_apply",
                "accessibility_autotag_form_fields",
                "accessibility_check",
                "accessibility_find_untagged",
                "accessibility_fix",
                "accessibility_figures",
                "accessibility_set_alt",
                "accessibility_tags",
                "accessibility_tag_content",
                "accessibility_set_tag_property",
                "accessibility_mark_tag_artifact",
                "accessibility_layout_table_to_blocks",
                "accessibility_move_tag",
                "pdfa_verify",
                "pdfa_convert",
                "standards_remove_id",
                "fill_sign_date_format",
                "doc_initial_view",
                "doc_audit_space",
                "image_hit",
                "text_fonts",
                "text_prepare",
                "text_edit_layout",
                "doc_revisions",
                "doc_optimize",
                "xfa_to_static",
                "doc_inspect",
            ],
        ),
    ],
    saves: &["pdf"],
};

/// The stand-in the tests write (`tests/crafts/stand_in.rs`): only in builds for working on Fileflop.
#[cfg(any(test, debug_assertions))]
pub const STAND_IN: &[Craft] = &[Craft {
    folder: "samplecraft",
    offered: &[
        read("read_text", &[]),
        read("report", &[]),
        read("picture", &[("count", Plain)]),
        read("go_to", &[("line", Plain)]),
        read("hang", &[]),
        read("flood", &[]),
        change("add_text", &[("text", Text), ("style", Plain)]),
        change("fail", &[]),
        change("spoil", &[]),
    ],
    runs: Some("run"),
    commands: &[change("text.upper", &[]), read("text.count", &[])],
    closed: &[(FILES, &["open", "save", "import_file"])],
    saves: &["txt"],
}];
#[cfg(not(any(test, debug_assertions)))]
pub const STAND_IN: &[Craft] = &[];

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    /// What each craft of `editors.lock` said to `tools/list`, kept as it was.
    fn said(folder: &str) -> Vec<Value> {
        let text = match folder {
            "wordcraft" => include_str!("../tests/crafts/wordcraft.json"),
            "gridcraft" => include_str!("../tests/crafts/gridcraft.json"),
            "deckcraft" => include_str!("../tests/crafts/deckcraft.json"),
            _ => include_str!("../tests/crafts/pdfcraft.json"),
        };
        serde_json::from_str::<Value>(text).unwrap()["tools"].as_array().unwrap().clone()
    }

    #[test]
    fn every_tool_of_every_craft_is_offered_or_closed_on_purpose() {
        for c in CRAFTS {
            let tools = said(c.folder);
            assert!(tools.len() > 15, "{}", c.folder);
            let names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
            for name in &names {
                let offered = c.tool(name).is_some() as usize + (c.runs == Some(name)) as usize;
                let closed = c.closed.iter().flat_map(|(_, n)| n.iter()).filter(|n| *n == name).count();
                assert_eq!(offered + closed, 1, "{}'s {name} is in {offered} of the offered and {closed} of the closed lists", c.folder);
            }
            // And nothing is listed that it doesn't have.
            for name in c.offered.iter().map(|t| &t.name).chain(c.runs.iter()).chain(c.closed.iter().flat_map(|(_, n)| n.iter())) {
                assert!(names.contains(name), "{} has no {name}", c.folder);
            }
        }
    }

    /// The arguments that are left out of a tool that is offered, one by one: each names a document, a file, a
    /// window or something agents have no use for. A new one in a craft's list fails here until it is looked at.
    const LEFT_OUT: &[&str] = &[
        "wordcraft get_text doc",
        "wordcraft inspect_document doc",
        "wordcraft render_page doc",
        "wordcraft select_text doc",
        "wordcraft type_text doc",
        "wordcraft insert_table doc",
        "deckcraft render_slide edit",
        "pdfcraft page_render hide_added_text",
        "pdfcraft page_render hide_text_block",
        "pdfcraft text_extract format",
        "pdfcraft text_find stop_at_limit",
        "pdfcraft text_word_count exclude_code",
        "pdfcraft text_word_count exclude_images",
        "pdfcraft text_word_count exclude_tables",
        "pdfcraft link_list text_links",
        "pdfcraft link_list text_links_from",
        "pdfcraft text_edit aligns",
        "pdfcraft text_edit char_spacing",
        "pdfcraft text_edit font",
        "pdfcraft text_edit font_resource",
        "pdfcraft text_edit line_spacing",
        "pdfcraft text_edit paragraph_spacing",
        "pdfcraft text_edit ranges",
        "pdfcraft text_edit scale",
        "pdfcraft page_add_text aligns",
        "pdfcraft page_add_text char_spacing",
        "pdfcraft page_add_text cmyk",
        "pdfcraft page_add_text font",
        "pdfcraft page_add_text gray",
        "pdfcraft page_rotate orientation",
        "pdfcraft page_rotate subset",
        "pdfcraft bookmark_add left",
        "pdfcraft bookmark_add top",
        "pdfcraft link_add highlight",
        "pdfcraft link_add zoom",
        "pdfcraft doc_header_footer margins",
        "pdfcraft doc_watermark file",
        "pdfcraft doc_watermark file_page",
        "pdfcraft doc_watermark offset_x",
        "pdfcraft doc_watermark offset_y",
        "pdfcraft doc_watermark scale",
        "pdfcraft redact_mark author",
        "pdfcraft redact_mark code_set",
        "pdfcraft redact_mark codes",
        "pdfcraft redact_mark fill",
        "pdfcraft redact_mark overlay",
        "pdfcraft redact_mark pattern",
        "pdfcraft redact_mark regex",
        "pdfcraft redact_mark validate",
        "pdfcraft redact_mark words",
    ];
    /// Of these two every argument for how a comment looks is left out, and the file of one kind of comment.
    const COMMENTS: &[&str] = &["comment_add", "comment_edit"];

    #[test]
    fn every_argument_offered_is_the_crafts_own_and_none_takes_a_file() {
        for c in CRAFTS {
            for t in said(c.folder) {
                let name = t["name"].as_str().unwrap();
                let Some(o) = c.tool(name) else { continue };
                let schema = &t["inputSchema"];
                let properties = schema["properties"].as_object().unwrap();
                for (arg, _) in o.args {
                    assert!(properties.contains_key(*arg), "{} {name} has no {arg}", c.folder);
                    // (A bookmark's "path" is where it is among the bookmarks: numbers.)
                    let numbers = properties[*arg]["items"]["type"] == "integer";
                    let file = ["path", "paths", "file", "files", "out", "out_dir", "folder", "image", "doc", "to_doc", "window"].contains(arg);
                    assert!(!file || (numbers && *arg == "path"), "{} {name} {arg}", c.folder);
                }
                for must in schema["required"].as_array().into_iter().flatten() {
                    let must = must.as_str().unwrap();
                    assert!(must == "doc" || o.args.iter().any(|(a, _)| *a == must), "{} {name} can't do without {must}", c.folder);
                }
                for arg in properties.keys().filter(|p| !o.args.iter().any(|(a, _)| a == p)) {
                    let known = (matches!(c.folder, "gridcraft" | "pdfcraft") && arg == "doc")
                        || (c.folder == "gridcraft" && arg == "window")
                        || COMMENTS.contains(&name)
                        || LEFT_OUT.contains(&format!("{} {name} {arg}", c.folder).as_str());
                    assert!(known, "{} {name} {arg} is new: offer it or leave it out", c.folder);
                }
            }
        }
    }

    /// The commands named are the crafts' own (`list_commands`), with the arguments they say they take, and none
    /// says it takes a file.
    #[test]
    fn every_command_offered_is_the_crafts_own_and_none_takes_a_file() {
        let all: Value = serde_json::from_str(include_str!("../tests/crafts/commands.json")).unwrap();
        for c in CRAFTS.iter().filter(|c| c.runs.is_some()) {
            for o in c.commands {
                let mut says = all[c.folder][o.name].as_str().unwrap_or_else(|| panic!("{} has no command {}", c.folder, o.name)).to_string();
                if says.contains("options of edit.find") {
                    says += all[c.folder]["edit.find"].as_str().unwrap();
                }
                for (arg, _) in o.args {
                    assert!(says.contains(arg), "{} {} says nothing of {arg}: {says}", c.folder, o.name);
                    assert!(!["path", "file", "data", "import"].contains(arg));
                }
            }
        }
        // GridCraft has no walls of its own: no tool that runs commands, ever.
        assert!(GRIDCRAFT.runs.is_none() && GRIDCRAFT.commands.is_empty());
    }

    /// The programs in the image are of the same versions as the editors, for both platforms.
    #[test]
    fn the_crafts_and_the_editors_in_the_image_are_of_one_version() {
        let lines = |t: &str| t.lines().filter(|l| !l.starts_with('#') && !l.trim().is_empty()).map(|l| l.split_whitespace().map(str::to_string).collect::<Vec<_>>()).collect::<Vec<_>>();
        let editors = lines(include_str!("../../../editors.lock"));
        let crafts = lines(include_str!("../../../crafts.lock"));
        assert_eq!(crafts.len(), CRAFTS.len() * 2);
        for c in CRAFTS {
            let version = &editors.iter().find(|e| e[0] == c.folder).unwrap()[1];
            for arch in ["amd64", "arm64"] {
                let line = crafts.iter().find(|l| l[0] == c.folder && l[2] == arch).unwrap();
                assert!(&line[1] == version && line[3].len() == 64 && line[4].contains(version.as_str()), "{line:?}");
            }
        }
    }

    #[test]
    fn only_endings_the_editor_opens_are_saved() {
        for c in CRAFTS {
            let e = crate::editor_names::EDITORS.iter().find(|e| e.folder == c.folder).unwrap();
            assert!(c.saves.iter().all(|x| e.endings.contains(x)), "{}", c.folder);
        }
    }
}
