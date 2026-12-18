//! Colours for code and data files in the text editor (a small hand-written reader per family of languages,
//! coloured from the theme), and checking and tidying JSON and XML. Tidying never changes text that doesn't
//! read: it says where the problem is instead.

use crate::lang::{t, tf};
use crate::theme::{mix, Pal};
use eframe::egui::{self, text::LayoutJob, Color32, FontId, TextFormat};
use std::ops::Range;

/// The families of languages that are coloured alike.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lang {
    Json,
    /// XML and HTML.
    Markup,
    Markdown,
    Yaml,
    /// TOML, INI and other `key = value` files.
    Ini,
    /// `//` and `/* */` comments: Rust, JavaScript, C, Java, Go, CSS…
    CLike,
    /// `#` comments: Python, shell, Ruby…
    Hash,
    /// `--` comments: SQL, Lua.
    Dash,
    Plain,
}

impl Lang {
    pub fn of(ext: &str) -> Lang {
        match ext {
            "json" | "jsonl" | "geojson" => Lang::Json,
            "xml" | "html" | "htm" => Lang::Markup,
            "md" | "markdown" => Lang::Markdown,
            "yaml" | "yml" => Lang::Yaml,
            "toml" | "ini" | "cfg" | "conf" | "env" => Lang::Ini,
            "rs" | "js" | "ts" | "jsx" | "tsx" | "c" | "h" | "cpp" | "hpp" | "java" | "kt" | "go" | "swift" | "cs" | "dart" | "gradle" | "php" | "css" | "scss" => Lang::CLike,
            "py" | "sh" | "bash" | "zsh" | "rb" | "ps1" => Lang::Hash,
            "sql" | "lua" => Lang::Dash,
            _ => Lang::Plain,
        }
    }

    /// The language a fenced code block names (```` ```rust ````).
    pub fn of_fence(name: &str) -> Lang {
        let n = name.trim().to_ascii_lowercase();
        match n.as_str() {
            "rust" => Lang::CLike,
            "javascript" | "typescript" | "java" | "kotlin" | "golang" | "csharp" | "c++" => Lang::CLike,
            "python" | "shell" | "ruby" | "console" | "powershell" => Lang::Hash,
            "yaml" => Lang::Yaml,
            "markdown" => Lang::Markdown,
            _ => Lang::of(&n),
        }
    }
}

/// What a piece of text is, for its colour.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tok {
    Plain,
    Comment,
    Str,
    Num,
    Keyword,
    /// A key of JSON or YAML, a tag's name, a section or heading.
    Name,
    /// An attribute's name, a link's address.
    Attr,
    Punct,
}

const KEYWORDS: &[&str] = &[
    "fn", "let", "mut", "const", "static", "struct", "enum", "impl", "trait", "pub", "use", "mod", "match", "if", "else", "for", "while", "loop", "return", "break", "continue", "in", "as", "where",
    "self", "Self", "true", "false", "null", "nil", "None", "Some", "Ok", "Err", "async", "await", "function", "var", "class", "extends", "new", "this", "import", "export", "from", "default",
    "typeof", "instanceof", "try", "catch", "finally", "throw", "throws", "void", "int", "float", "double", "char", "bool", "boolean", "string", "long", "short", "unsigned", "public",
    "private", "protected", "package", "interface", "func", "go", "defer", "type", "map", "chan", "select", "case", "switch", "do", "namespace", "using", "override", "final", "val", "fun",
    "when", "object", "is", "not", "and", "or", "def", "elif", "lambda", "with", "yield", "pass", "raise", "except", "global", "del", "echo", "fi", "then", "esac", "done", "local", "True",
    "False", "undefined", "unsafe", "crate", "super", "dyn", "ref", "move", "end", "begin", "unless", "require", "include",
];

const SQL_KEYWORDS: &[&str] = &[
    "select", "from", "where", "insert", "into", "values", "update", "set", "delete", "create", "table", "drop", "alter", "add", "index", "on", "join", "left", "right", "inner", "outer", "group",
    "by", "order", "having", "limit", "offset", "as", "and", "or", "not", "null", "is", "in", "like", "between", "distinct", "union", "all", "primary", "key", "foreign", "references", "default",
    "case", "when", "then", "else", "end", "true", "false", "asc", "desc", "exists", "view", "begin", "commit", "rollback", "function", "local", "return", "if", "for", "while", "do", "nil",
];

fn ident_start(c: char) -> bool {
    c.is_alphabetic() || c == '_'
}
fn ident_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The pieces of `text` that are not plain, in order (plain text is what lies between them).
pub fn tokens(lang: Lang, text: &str) -> Vec<(Range<usize>, Tok)> {
    match lang {
        Lang::Plain => Vec::new(),
        Lang::Json => json_tokens(text),
        Lang::Markup => markup_tokens(text),
        Lang::Markdown => markdown_tokens(text),
        Lang::Yaml | Lang::Ini => line_tokens(lang, text),
        Lang::CLike | Lang::Hash | Lang::Dash => code_tokens(lang, text),
    }
}

/// The end of a quoted string starting at `at` (the quote), stopping at the end of the line unless `multi`.
fn string_end(b: &[u8], at: usize, multi: bool) -> usize {
    let q = b[at];
    let mut i = at + 1;
    while i < b.len() {
        match b[i] {
            b'\\' => i += 2,
            b'\n' if !multi => return i,
            c if c == q => return i + 1,
            _ => i += 1,
        }
    }
    b.len()
}

/// The end of a number starting at `at`.
fn number_end(text: &str, at: usize) -> usize {
    text[at..].char_indices().find(|(_, c)| !(c.is_ascii_alphanumeric() || *c == '.' || *c == '_')).map(|(i, _)| at + i).unwrap_or(text.len())
}

fn code_tokens(lang: Lang, text: &str) -> Vec<(Range<usize>, Tok)> {
    let b = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    let line_comment: &[&str] = match lang {
        Lang::CLike => &["//"],
        Lang::Hash => &["#"],
        _ => &["--"],
    };
    while i < b.len() {
        let rest = &text[i..];
        if line_comment.iter().any(|c| rest.starts_with(c)) {
            let end = rest.find('\n').map(|n| i + n).unwrap_or(b.len());
            out.push((i..end, Tok::Comment));
            i = end;
            continue;
        }
        if lang != Lang::Hash && rest.starts_with("/*") {
            let end = rest[2..].find("*/").map(|n| i + 2 + n + 2).unwrap_or(b.len());
            out.push((i..end, Tok::Comment));
            i = end;
            continue;
        }
        let c = rest.chars().next().unwrap_or(' ');
        match c {
            '"' | '`' => {
                let end = string_end(b, i, c == '`' || (lang == Lang::Hash && rest.starts_with("\"\"\"")));
                out.push((i..end, Tok::Str));
                i = end;
            }
            '\'' => {
                // A quote that closes soon on the same line is a string; else (a Rust lifetime, an
                // apostrophe in a comment-less shell line) it is left alone.
                let end = string_end(b, i, false);
                let closed = end - i >= 3 && b.get(end - 1) == Some(&b'\'');
                let inner = if closed { &text[i + 1..end - 1] } else { "" };
                if lang != Lang::CLike || (closed && (inner.chars().count() == 1 || (inner.starts_with('\\') && inner.len() <= 10))) {
                    out.push((i..end, Tok::Str));
                    i = end;
                } else {
                    i += 1;
                }
            }
            c if c.is_ascii_digit() => {
                let end = number_end(text, i);
                out.push((i..end, Tok::Num));
                i = end;
            }
            c if ident_start(c) => {
                let end = rest.char_indices().find(|(_, c)| !ident_char(*c)).map(|(n, _)| i + n).unwrap_or(b.len());
                let word = &text[i..end];
                let key = if lang == Lang::Dash { SQL_KEYWORDS.contains(&word.to_ascii_lowercase().as_str()) } else { KEYWORDS.contains(&word) };
                if key {
                    out.push((i..end, Tok::Keyword));
                }
                i = end;
            }
            '{' | '}' | '(' | ')' | '[' | ']' | ';' | ',' => {
                out.push((i..i + 1, Tok::Punct));
                i += 1;
            }
            c => i += c.len_utf8(),
        }
    }
    out
}

fn json_tokens(text: &str) -> Vec<(Range<usize>, Tok)> {
    let b = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'"' => {
                let end = string_end(b, i, false);
                let after = text[end..].trim_start();
                out.push((i..end, if after.starts_with(':') { Tok::Name } else { Tok::Str }));
                i = end;
            }
            b'-' | b'0'..=b'9' => {
                let end = text[i + 1..].find(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | 'e' | 'E' | '+' | '-'))).map(|n| i + 1 + n).unwrap_or(b.len());
                out.push((i..end, Tok::Num));
                i = end;
            }
            b'{' | b'}' | b'[' | b']' | b':' | b',' => {
                out.push((i..i + 1, Tok::Punct));
                i += 1;
            }
            c if c.is_ascii_alphabetic() => {
                let end = text[i..].find(|c: char| !c.is_ascii_alphabetic()).map(|n| i + n).unwrap_or(b.len());
                if matches!(&text[i..end], "true" | "false" | "null") {
                    out.push((i..end, Tok::Keyword));
                }
                i = end;
            }
            _ => i += 1,
        }
    }
    out
}

fn markup_tokens(text: &str) -> Vec<(Range<usize>, Tok)> {
    let b = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let rest = &text[i..];
        if rest.starts_with("<!--") {
            let end = rest.find("-->").map(|n| i + n + 3).unwrap_or(b.len());
            out.push((i..end, Tok::Comment));
            i = end;
        } else if rest.starts_with("<![CDATA[") {
            let end = rest.find("]]>").map(|n| i + n + 3).unwrap_or(b.len());
            out.push((i..end, Tok::Str));
            i = end;
        } else if rest.starts_with("<?") || rest.starts_with("<!") {
            let end = rest.find('>').map(|n| i + n + 1).unwrap_or(b.len());
            out.push((i..end, Tok::Keyword));
            i = end;
        } else if b[i] == b'<' {
            let start = i;
            i += if rest.starts_with("</") { 2 } else { 1 };
            out.push((start..i, Tok::Punct));
            let name_end = text[i..].find(|c: char| c.is_whitespace() || c == '>' || c == '/').map(|n| i + n).unwrap_or(b.len());
            out.push((i..name_end, Tok::Name));
            i = name_end;
            // Attributes, to the end of the tag.
            while i < b.len() && b[i] != b'>' {
                match b[i] {
                    b'"' | b'\'' => {
                        let end = string_end(b, i, true);
                        out.push((i..end, Tok::Str));
                        i = end;
                    }
                    b'/' | b'=' => {
                        out.push((i..i + 1, Tok::Punct));
                        i += 1;
                    }
                    c if c.is_ascii_whitespace() => i += 1,
                    _ => {
                        let n = text[i..].find(|c: char| c.is_whitespace() || matches!(c, '=' | '>' | '/' | '"' | '\'')).unwrap_or(text.len() - i);
                        let end = if n == 0 { i + text[i..].chars().next().map(char::len_utf8).unwrap_or(1) } else { i + n };
                        out.push((i..end, Tok::Attr));
                        i = end;
                    }
                }
            }
            if i < b.len() {
                out.push((i..i + 1, Tok::Punct));
                i += 1;
            }
        } else if b[i] == b'&' {
            let end = rest.find(';').filter(|n| *n < 12).map(|n| i + n + 1).unwrap_or(i + 1);
            out.push((i..end, Tok::Num));
            i = end;
        } else {
            i += rest.chars().next().map(char::len_utf8).unwrap_or(1);
        }
    }
    out
}

/// Starts of the lines of `text`, with each line (without its line end).
fn lines_at(text: &str) -> impl Iterator<Item = (usize, &str)> {
    let mut at = 0;
    text.split('\n').map(move |l| {
        let start = at;
        at += l.len() + 1;
        (start, l)
    })
}

fn markdown_tokens(text: &str) -> Vec<(Range<usize>, Tok)> {
    let mut out = Vec::new();
    let mut fenced = false;
    for (at, line) in lines_at(text) {
        let t = line.trim_start();
        let lead = line.len() - t.len();
        if t.starts_with("```") || t.starts_with("~~~") {
            fenced = !fenced;
            out.push((at..at + line.len(), Tok::Str));
            continue;
        }
        if fenced {
            out.push((at..at + line.len(), Tok::Str));
            continue;
        }
        if t.starts_with('#') && t.trim_start_matches('#').starts_with(' ') {
            out.push((at..at + line.len(), Tok::Name));
            continue;
        }
        if t.starts_with('>') {
            out.push((at + lead..at + lead + 1, Tok::Keyword));
        }
        let marker = ["- ", "* ", "+ "].iter().any(|m| t.starts_with(m)) || {
            let digits = t.chars().take_while(|c| c.is_ascii_digit()).count();
            digits > 0 && (t[digits..].starts_with(". ") || t[digits..].starts_with(") "))
        };
        if marker {
            let end = t.find(' ').unwrap_or(0);
            out.push((at + lead..at + lead + end, Tok::Keyword));
        }
        // Inline code and links' addresses.
        let b = line.as_bytes();
        let mut i = 0;
        while i < b.len() {
            if b[i] == b'`' {
                let end = line[i + 1..].find('`').map(|n| i + 1 + n + 1).unwrap_or(b.len());
                out.push((at + i..at + end, Tok::Str));
                i = end;
            } else if b[i] == b']' && line[i + 1..].starts_with('(') {
                let end = line[i + 1..].find(')').map(|n| i + 1 + n + 1).unwrap_or(b.len());
                out.push((at + i + 1..at + end, Tok::Attr));
                i = end;
            } else {
                i += 1;
            }
        }
    }
    out
}

/// YAML and `key = value` files, line by line.
fn line_tokens(lang: Lang, text: &str) -> Vec<(Range<usize>, Tok)> {
    let mut out = Vec::new();
    for (at, line) in lines_at(text) {
        let t = line.trim_start();
        let lead = line.len() - t.len();
        if t.starts_with('#') || (lang == Lang::Ini && t.starts_with(';')) {
            out.push((at + lead..at + line.len(), Tok::Comment));
            continue;
        }
        if lang == Lang::Ini && t.starts_with('[') {
            out.push((at + lead..at + line.len(), Tok::Name));
            continue;
        }
        let (sep, key_from) = if lang == Lang::Yaml {
            let from = if t.starts_with("- ") { lead + 2 } else { lead };
            (line[from..].find(": ").or_else(|| line[from..].strip_suffix(':').map(|s| s.len())).map(|n| from + n), from)
        } else {
            (line.find('='), lead)
        };
        let value_from = match sep {
            Some(s) if s > key_from && !line[key_from..s].contains(['"', '\'']) => {
                out.push((at + key_from..at + s, Tok::Name));
                s + 1
            }
            _ => key_from,
        };
        let v = line[value_from..].trim();
        if v.is_empty() {
            continue;
        }
        let v_at = at + value_from + (line[value_from..].len() - line[value_from..].trim_start().len());
        // The value: a string, a number or a word that means yes, no or nothing; a comment after it.
        let comment = v.find(" #").filter(|_| !v.starts_with(['"', '\'']));
        let value = comment.map(|c| &v[..c]).unwrap_or(v).trim_end();
        let tok = if value.starts_with(['"', '\'']) {
            Some(Tok::Str)
        } else if value.parse::<f64>().is_ok() {
            Some(Tok::Num)
        } else if matches!(value, "true" | "false" | "null" | "yes" | "no" | "on" | "off" | "~") {
            Some(Tok::Keyword)
        } else {
            None
        };
        if let Some(tok) = tok {
            out.push((v_at..v_at + value.len(), tok));
        }
        if let Some(c) = comment {
            out.push((v_at + c + 1..at + line.len(), Tok::Comment));
        }
    }
    out
}

/// The colour of a kind of text, from the theme.
pub fn ink(tok: Tok, pal: &Pal) -> Color32 {
    let deep = if pal.dark { 0.15 } else { 0.4 };
    match tok {
        Tok::Plain => pal.text,
        Tok::Comment => mix(pal.faint, pal.subtle, 0.45),
        Tok::Str => mix(pal.good, pal.text, deep),
        Tok::Num => mix(pal.star, pal.text, if pal.dark { 0.2 } else { 0.5 }),
        Tok::Keyword => pal.accent,
        Tok::Name => mix(pal.accent, pal.text, 0.35),
        Tok::Attr => mix(pal.danger, pal.text, deep + 0.1),
        Tok::Punct => pal.subtle,
    }
}

/// Above this, the editor shows the text without colours (reading it again at every key would be slow).
pub const COLOUR_MOST: usize = 400_000;

/// `text` laid out in `font`, coloured as `lang`.
pub fn job(lang: Lang, text: &str, font: FontId, pal: &Pal) -> LayoutJob {
    let mut job = LayoutJob::default();
    let fmt = |tok: Tok| TextFormat { font_id: font.clone(), color: ink(tok, pal), italics: false, ..Default::default() };
    let toks = if text.len() <= COLOUR_MOST { tokens(lang, text) } else { Vec::new() };
    let mut at = 0;
    for (r, tok) in toks {
        // (Pieces are in order; one that overlaps the last, or isn't on a character's edge, is skipped.)
        if r.start < at || r.end > text.len() || r.start >= r.end || !text.is_char_boundary(r.start) || !text.is_char_boundary(r.end) {
            continue;
        }
        if r.start > at {
            job.append(&text[at..r.start], 0.0, fmt(Tok::Plain));
        }
        job.append(&text[r.clone()], 0.0, fmt(tok));
        at = r.end;
    }
    if at < text.len() {
        job.append(&text[at..], 0.0, fmt(Tok::Plain));
    }
    job
}

/// Ready for a `TextEdit`'s layouter: wrapped at `width`.
pub fn galley(ui: &egui::Ui, lang: Lang, text: &str, font: FontId, pal: &Pal, width: f32) -> std::sync::Arc<egui::Galley> {
    let mut j = job(lang, text, font, pal);
    j.wrap.max_width = width;
    ui.painter().layout_job(j)
}

// ───────────────────────── JSON ─────────────────────────

/// Where JSON doesn't read, and what is wrong there: (line, words).
pub fn json_problem(text: &str) -> Option<(usize, String)> {
    let e = serde_json::from_str::<serde::de::IgnoredAny>(text).err()?;
    let words = e.to_string();
    let words = words.split(" at line ").next().unwrap_or_default().replace('`', "\"");
    Some((e.line().max(1), words))
}

/// JSON laid out again, two spaces a level, keys and numbers exactly as written. Refused, unchanged, when
/// it doesn't read.
pub fn format_json(text: &str) -> Result<String, String> {
    if let Some((line, words)) = json_problem(text) {
        return Err(tf("This isn't valid JSON (line {line}: {words}), so it was left as it is.", &[("line", &line), ("words", &words)]));
    }
    let mut out = String::with_capacity(text.len() + text.len() / 4);
    let mut depth = 0usize;
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    let newline = |out: &mut String, depth: usize| {
        out.push('\n');
        for _ in 0..depth {
            out.push_str("  ");
        }
    };
    while i < chars.len() {
        let c = chars[i];
        match c {
            '"' => {
                out.push('"');
                i += 1;
                while i < chars.len() {
                    out.push(chars[i]);
                    if chars[i] == '\\' && i + 1 < chars.len() {
                        out.push(chars[i + 1]);
                        i += 2;
                        continue;
                    }
                    i += 1;
                    if chars[i - 1] == '"' {
                        break;
                    }
                }
                continue;
            }
            '{' | '[' => {
                let close = if c == '{' { '}' } else { ']' };
                let next = chars[i + 1..].iter().position(|c| !c.is_whitespace()).map(|n| i + 1 + n);
                if next.map(|n| chars[n] == close).unwrap_or(false) {
                    out.push(c);
                    out.push(close);
                    i = next.unwrap() + 1;
                    continue;
                }
                out.push(c);
                depth += 1;
                newline(&mut out, depth);
            }
            '}' | ']' => {
                depth = depth.saturating_sub(1);
                newline(&mut out, depth);
                out.push(c);
            }
            ',' => {
                out.push(',');
                newline(&mut out, depth);
            }
            ':' => out.push_str(": "),
            c if c.is_whitespace() => {}
            c => out.push(c),
        }
        i += 1;
    }
    out.push('\n');
    Ok(out)
}

// ───────────────────────── XML ─────────────────────────

#[derive(Debug)]
enum XNode {
    /// An element: its start tag, its end tag (None: `<a/>`), and what is inside.
    El { open: Range<usize>, close: Option<Range<usize>>, kids: Vec<XNode> },
    Text(Range<usize>),
    /// Comments, processing instructions, the doctype: kept as they are.
    Other(Range<usize>),
    /// `<![CDATA[…]]>`: text.
    Cdata(Range<usize>),
}

fn line_of(text: &str, at: usize) -> usize {
    text[..at.min(text.len())].matches('\n').count() + 1
}

fn name_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | ':') || !c.is_ascii()
}

/// The elements of an XML text, checked to be well formed: (line, words) where it isn't.
fn read_xml(text: &str) -> Result<Vec<XNode>, (usize, String)> {
    let b = text.as_bytes();
    let bad = |at: usize, words: &str| Err((line_of(text, at), words.to_string()));
    // Each open element: its name, where its start tag is, and its children so far.
    let mut stack: Vec<(String, Range<usize>, Vec<XNode>)> = Vec::new();
    let mut top: Vec<XNode> = Vec::new();
    let mut roots = 0;
    let mut i = 0;
    let push = |stack: &mut Vec<(String, Range<usize>, Vec<XNode>)>, top: &mut Vec<XNode>, n: XNode| match stack.last_mut() {
        Some(s) => s.2.push(n),
        None => top.push(n),
    };
    while i < b.len() {
        let rest = &text[i..];
        if rest.starts_with("<!--") {
            let Some(n) = rest[4..].find("-->") else { return bad(i, t("a comment isn't closed with -->")) };
            push(&mut stack, &mut top, XNode::Other(i..i + 4 + n + 3));
            i += 4 + n + 3;
        } else if rest.starts_with("<![CDATA[") {
            let Some(n) = rest.find("]]>") else { return bad(i, t("a CDATA section isn't closed with ]]>")) };
            if stack.is_empty() {
                return bad(i, t("text outside the main element"));
            }
            push(&mut stack, &mut top, XNode::Cdata(i..i + n + 3));
            i += n + 3;
        } else if rest.starts_with("<?") {
            let Some(n) = rest.find("?>") else { return bad(i, t("a <? … ?> isn't closed")) };
            push(&mut stack, &mut top, XNode::Other(i..i + n + 2));
            i += n + 2;
        } else if rest.starts_with("<!") {
            if !stack.is_empty() || roots > 0 {
                return bad(i, t("a <!DOCTYPE …> belongs before the main element"));
            }
            // (A doctype may hold declarations in [ … ].)
            let mut depth = 0i32;
            let mut end = None;
            for (n, c) in rest.char_indices().skip(2) {
                match c {
                    '[' => depth += 1,
                    ']' => depth -= 1,
                    '>' if depth <= 0 => {
                        end = Some(n);
                        break;
                    }
                    _ => {}
                }
            }
            let Some(n) = end else { return bad(i, t("a <!DOCTYPE …> isn't closed")) };
            push(&mut stack, &mut top, XNode::Other(i..i + n + 1));
            i += n + 1;
        } else if rest.starts_with("</") {
            let name: String = rest[2..].chars().take_while(|c| name_char(*c)).collect();
            let after = rest[2 + name.len()..].trim_start();
            if !after.starts_with('>') {
                return bad(i, t("an end tag isn't closed with >"));
            }
            let end = i + rest.len() - after.len() + 1;
            let Some((open_name, open, kids)) = stack.pop() else { return bad(i, &tf("</{name}> closes nothing", &[("name", &name)])) };
            if open_name != name {
                return bad(i, &tf("<{open_name}> is closed with </{name}>", &[("open_name", &open_name), ("name", &name)]));
            }
            push(&mut stack, &mut top, XNode::El { open, close: Some(i..end), kids });
            i = end;
        } else if b[i] == b'<' {
            let name: String = rest[1..].chars().take_while(|c| name_char(*c)).collect();
            if name.is_empty() || name.starts_with(|c: char| c.is_ascii_digit() || c == '-' || c == '.') {
                return bad(i, t("a < that doesn't start a tag (write &lt; for the sign itself)"));
            }
            if stack.is_empty() {
                roots += 1;
                if roots > 1 {
                    return bad(i, t("a second main element (there may be only one)"));
                }
            }
            let mut j = i + 1 + name.len();
            let mut seen: Vec<String> = Vec::new();
            let closed_self = loop {
                let had_space = text[j..].starts_with(|c: char| c.is_whitespace());
                j = text.len() - text[j..].trim_start().len();
                let r = &text[j..];
                if r.is_empty() {
                    return bad(i, &tf("the tag <{name}> isn't closed with >", &[("name", &name)]));
                }
                if r.starts_with("/>") {
                    j += 2;
                    break true;
                }
                if r.starts_with('>') {
                    j += 1;
                    break false;
                }
                if !had_space {
                    return bad(j, &tf("something unexpected in the tag <{name}>", &[("name", &name)]));
                }
                let attr: String = r.chars().take_while(|c| name_char(*c)).collect();
                if attr.is_empty() {
                    return bad(j, &tf("something unexpected in the tag <{name}>", &[("name", &name)]));
                }
                if seen.contains(&attr) {
                    return bad(j, &tf("the attribute {attr} is there twice", &[("attr", &attr)]));
                }
                j += attr.len();
                let r2 = text[j..].trim_start();
                if !r2.starts_with('=') {
                    return bad(j, &tf("the attribute {attr} has no value", &[("attr", &attr)]));
                }
                let r3 = r2[1..].trim_start();
                let q = r3.chars().next().unwrap_or(' ');
                if q != '"' && q != '\'' {
                    return bad(j, &tf("the value of {attr} isn't in quotes", &[("attr", &attr)]));
                }
                let start = text.len() - r3.len() + 1;
                let Some(n) = text[start..].find(q) else { return bad(j, &tf("the value of {attr} isn't closed", &[("attr", &attr)])) };
                if text[start..start + n].contains('<') {
                    return bad(j, &tf("the value of {attr} holds a <", &[("attr", &attr)]));
                }
                seen.push(attr);
                j = start + n + 1;
            };
            if closed_self {
                push(&mut stack, &mut top, XNode::El { open: i..j, close: None, kids: Vec::new() });
            } else {
                stack.push((name, i..j, Vec::new()));
            }
            i = j;
        } else {
            let end = rest.find('<').map(|n| i + n).unwrap_or(b.len());
            let chunk = &text[i..end];
            if stack.is_empty() && !chunk.trim().is_empty() {
                return bad(i + (chunk.len() - chunk.trim_start().len()), t("text outside the main element"));
            }
            // Every & starts a named or numbered character (&amp; &#38;).
            let mut from = 0;
            while let Some(n) = chunk[from..].find('&') {
                let at = from + n;
                let r = &chunk[at + 1..];
                let len = r.find(';').filter(|l| *l > 0 && r[..*l].chars().all(|c| c.is_alphanumeric() || c == '#')).ok_or(());
                if len.is_err() {
                    return bad(i + at, t("an & that doesn't start a character like &amp;"));
                }
                from = at + 1;
            }
            push(&mut stack, &mut top, XNode::Text(i..end));
            i = end;
        }
    }
    if let Some((name, open, _)) = stack.last() {
        return bad(open.start, &tf("<{name}> is never closed", &[("name", &name)]));
    }
    if roots == 0 {
        return bad(text.len(), t("there is no element"));
    }
    Ok(top)
}

/// Where XML isn't well formed, and what is wrong there: (line, words).
pub fn xml_problem(text: &str) -> Option<(usize, String)> {
    read_xml(text).err()
}

/// XML laid out again, two spaces a level. Only the space between tags changes: an element holding text
/// keeps everything inside it exactly as it is. Refused, unchanged, when it isn't well formed.
pub fn format_xml(text: &str) -> Result<String, String> {
    let nodes = read_xml(text).map_err(|(line, words)| tf("This isn't valid XML (line {line}: {words}), so it was left as it is.", &[("line", &line), ("words", &words)]))?;
    fn put(text: &str, n: &XNode, depth: usize, out: &mut String) {
        let indent = "  ".repeat(depth);
        match n {
            XNode::Text(r) if text[r.clone()].trim().is_empty() => {}
            XNode::Text(r) | XNode::Other(r) | XNode::Cdata(r) => {
                out.push_str(&indent);
                out.push_str(&text[r.clone()]);
                out.push('\n');
            }
            XNode::El { open, close: None, .. } => {
                out.push_str(&indent);
                out.push_str(&text[open.clone()]);
                out.push('\n');
            }
            XNode::El { open, close: Some(close), kids } => {
                let has_el = kids.iter().any(|k| matches!(k, XNode::El { .. }));
                let has_text = kids.iter().any(|k| matches!(k, XNode::Cdata(_)) || matches!(k, XNode::Text(r) if !text[r.clone()].trim().is_empty()));
                out.push_str(&indent);
                if !has_el || has_text {
                    // Text, or text mixed with elements: exactly as it is.
                    out.push_str(&text[open.start..close.end]);
                } else {
                    out.push_str(&text[open.clone()]);
                    out.push('\n');
                    for k in kids {
                        put(text, k, depth + 1, out);
                    }
                    out.push_str(&indent);
                    out.push_str(&text[close.clone()]);
                }
                out.push('\n');
            }
        }
    }
    let mut out = String::with_capacity(text.len() + text.len() / 4);
    for n in &nodes {
        put(text, n, 0, &mut out);
    }
    Ok(out)
}

/// What is wrong with a file of this ending, if it is one that is checked (JSON, XML).
pub fn problem(ext: &str, text: &str) -> Option<String> {
    let (line, words, what) = match ext {
        "json" => json_problem(text).map(|(l, w)| (l, w, "JSON"))?,
        "xml" => xml_problem(text).map(|(l, w)| (l, w, "XML"))?,
        _ => return None,
    };
    Some(tf("Not valid {what}: line {line}, {words}.", &[("what", &what), ("line", &line), ("words", &words)]))
}

/// Tidies a file of this ending, if it is one that can be tidied.
pub fn format(ext: &str, text: &str) -> Option<Result<String, String>> {
    match ext {
        "json" => Some(format_json(text)),
        "xml" => Some(format_xml(text)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_is_laid_out_with_keys_and_numbers_as_written() {
        let text = r#"{"b":1.50,"a":[1,2,{}],"c":{"d":"x \" , { y","e":[]},"f":-2e10,"g":true,"h":null}"#;
        let want = "{\n  \"b\": 1.50,\n  \"a\": [\n    1,\n    2,\n    {}\n  ],\n  \"c\": {\n    \"d\": \"x \\\" , { y\",\n    \"e\": []\n  },\n  \"f\": -2e10,\n  \"g\": true,\n  \"h\": null\n}\n";
        assert_eq!(format_json(text).unwrap(), want);
        // Again: the same.
        assert_eq!(format_json(want).unwrap(), want);
        // Letters beyond ASCII and escapes stay.
        assert_eq!(format_json("[\"é\\u00e9\"]").unwrap(), "[\n  \"é\\u00e9\"\n]\n");
    }

    #[test]
    fn json_that_doesnt_read_is_refused_with_its_line() {
        let text = "{\n  \"a\": 1\n  \"b\": 2\n}";
        let e = format_json(text).unwrap_err();
        assert!(e.contains("line 3"), "{e}");
        assert_eq!(json_problem(text).unwrap().0, 3);
        assert!(json_problem("{\"a\": [1, 2]}").is_none());
        assert!(json_problem("").is_some(), "an empty file isn't JSON");
        assert_eq!(problem("json", "[1,]").unwrap(), "Not valid JSON: line 1, expected value.");
        assert!(problem("txt", "[1,]").is_none(), "only JSON and XML are checked");
    }

    #[test]
    fn xml_is_laid_out_and_text_is_kept_as_it_is() {
        let text = "<?xml version=\"1.0\"?>\n<!-- notes -->\n<a x=\"1\" y='a > b'><b>  some text  </b><c/>\n\n<d><e>1</e></d><p>mixed <i>text</i> here</p><![CDATA[x]]></a>";
        // (The CDATA makes `a` mixed: kept as it is.)
        let out = format_xml(text).unwrap();
        assert_eq!(out, "<?xml version=\"1.0\"?>\n<!-- notes -->\n<a x=\"1\" y='a > b'><b>  some text  </b><c/>\n\n<d><e>1</e></d><p>mixed <i>text</i> here</p><![CDATA[x]]></a>\n");
        let text = "<a x=\"1\"><b>  some text  </b><c/>\n\n<d><e>1</e><!--n--></d><p>mixed <i>text</i> here</p></a>";
        assert_eq!(format_xml(text).unwrap(), "<a x=\"1\">\n  <b>  some text  </b>\n  <c/>\n  <d>\n    <e>1</e>\n    <!--n-->\n  </d>\n  <p>mixed <i>text</i> here</p>\n</a>\n");
        let once = format_xml(text).unwrap();
        assert_eq!(format_xml(&once).unwrap(), once, "the same again");
        assert!(format_xml("<!DOCTYPE note [<!ELEMENT note (#PCDATA)>]><note>&amp; &#38;</note>").is_ok());
    }

    #[test]
    fn xml_that_isnt_well_formed_is_refused_with_its_line() {
        for (text, line, words) in [
            ("<a>\n<b>\n</a>", 3, "<b> is closed with </a>"),
            ("<a>\n<b></b>", 1, "<a> is never closed"),
            ("<a/><b/>", 1, "a second main element"),
            ("<a x=1/>", 1, "isn't in quotes"),
            ("<a x=\"1\" x=\"2\"/>", 1, "there twice"),
            ("<a>\n  1 < 2</a>", 2, "doesn't start a tag"),
            ("<a>fish & chips</a>", 1, "an & that"),
            ("text<a/>", 1, "text outside"),
            ("", 1, "no element"),
            ("<a><!-- x </a>", 1, "comment isn't closed"),
            ("</a>", 1, "closes nothing"),
        ] {
            let (l, w) = xml_problem(text).unwrap_or_else(|| panic!("{text} should be refused"));
            assert!(l == line && w.contains(words), "{text}: line {l}, {w}");
            assert!(format_xml(text).is_err());
        }
    }

    #[test]
    fn colours_find_strings_comments_keys_and_tags() {
        let kinds = |lang: Lang, text: &str| tokens(lang, text).into_iter().map(|(r, t)| (text[r].to_string(), t)).collect::<Vec<_>>();
        let j = kinds(Lang::Json, r#"{"key": "value", "n": -1.5e3, "t": true}"#);
        assert!(j.contains(&("\"key\"".into(), Tok::Name)) && j.contains(&("\"value\"".into(), Tok::Str)) && j.contains(&("-1.5e3".into(), Tok::Num)) && j.contains(&("true".into(), Tok::Keyword)), "{j:?}");
        let r = kinds(Lang::CLike, "fn main() { let s = \"hi\"; // done\n let x: &'a str = 'c'; }");
        assert!(r.contains(&("fn".into(), Tok::Keyword)) && r.contains(&("\"hi\"".into(), Tok::Str)) && r.contains(&("// done".into(), Tok::Comment)) && r.contains(&("'c'".into(), Tok::Str)), "{r:?}");
        assert!(!r.iter().any(|(t, _)| t.starts_with("'a")), "a lifetime is not a string: {r:?}");
        let x = kinds(Lang::Markup, "<a href=\"x\">t &amp; <!-- c --></a>");
        assert!(x.contains(&("a".into(), Tok::Name)) && x.contains(&("href".into(), Tok::Attr)) && x.contains(&("\"x\"".into(), Tok::Str)) && x.contains(&("<!-- c -->".into(), Tok::Comment)) && x.contains(&("&amp;".into(), Tok::Num)), "{x:?}");
        let y = kinds(Lang::Yaml, "name: fileflop # the name\nport: 8080\n- on: true");
        assert!(y.contains(&("name".into(), Tok::Name)) && y.contains(&("8080".into(), Tok::Num)) && y.contains(&("# the name".into(), Tok::Comment)) && y.contains(&("true".into(), Tok::Keyword)), "{y:?}");
        let q = kinds(Lang::Dash, "SELECT a FROM t -- all");
        assert!(q.contains(&("SELECT".into(), Tok::Keyword)) && q.contains(&("-- all".into(), Tok::Comment)), "{q:?}");
        // Pieces never overlap and always fall on characters' edges, whatever the text.
        for lang in [Lang::Json, Lang::Markup, Lang::Markdown, Lang::Yaml, Lang::Ini, Lang::CLike, Lang::Hash, Lang::Dash] {
            for text in ["é\"ü", "<é a='ö", "'ä", "# ü: ö", "[é]\nä=ö", "`é", "&é;", "<a é=\"1\">"] {
                let mut at = 0;
                for (r, _) in tokens(lang, text) {
                    assert!(r.start >= at && r.end <= text.len() && text.is_char_boundary(r.start) && text.is_char_boundary(r.end), "{lang:?} {text:?} {r:?}");
                    at = r.end;
                }
            }
        }
    }
}
