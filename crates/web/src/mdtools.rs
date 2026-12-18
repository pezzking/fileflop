//! What the buttons above the Markdown editor do to the text: marks around what is chosen (bold, italic…),
//! marks before the chosen lines (a heading, a list, a quote), and things put in (a link, a code block, a
//! table, a line). Each takes the text and what is chosen in it, and gives the new text and what is chosen
//! then. Places are counted in characters, as the text area counts them.

use crate::lang::{t, tf};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tool {
    Bold,
    Italic,
    Strike,
    Code,
    Heading(u8),
    Bullets,
    Numbers,
    Tasks,
    Quote,
    Link,
    CodeBlock,
    /// Rows under the heading row, and columns.
    Table(usize, usize),
    Rule,
}

/// The byte a character place is at.
fn byte_of(text: &str, chars: usize) -> usize {
    text.char_indices().nth(chars).map(|(i, _)| i).unwrap_or(text.len())
}

fn chars_to(text: &str, byte: usize) -> usize {
    text[..byte.min(text.len())].chars().count()
}

/// Does the tool to the text. `chosen` is what is selected (two ends, in any order; the same twice for a
/// cursor alone).
pub fn apply(text: &str, chosen: (usize, usize), tool: Tool) -> (String, (usize, usize)) {
    let a = byte_of(text, chosen.0.min(chosen.1));
    let b = byte_of(text, chosen.0.max(chosen.1));
    let (new, (x, y)) = match tool {
        Tool::Bold => around(text, a, b, "**", t("bold text")),
        Tool::Italic => around(text, a, b, "*", t("italic text")),
        Tool::Strike => around(text, a, b, "~~", t("struck text")),
        Tool::Code => around(text, a, b, "`", t("code")),
        Tool::Heading(_) | Tool::Bullets | Tool::Numbers | Tool::Tasks | Tool::Quote => before_lines(text, a, b, tool),
        Tool::Link => link(text, a, b),
        Tool::CodeBlock => code_block(text, a, b),
        Tool::Table(rows, cols) => {
            let (table, first) = table(rows, cols);
            put_block(text, b, &table, Some(first))
        }
        Tool::Rule => put_block(text, b, "---", None),
    };
    let chosen = (chars_to(&new, x), chars_to(&new, y));
    (new, chosen)
}

/// How many of `c` stand right before `at`.
fn run_before(text: &str, at: usize, c: char) -> usize {
    text[..at].chars().rev().take_while(|x| *x == c).count()
}

fn run_after(text: &str, at: usize, c: char) -> usize {
    text[at..].chars().take_while(|x| *x == c).count()
}

/// Marks around what is chosen; taken away again when they are there already. With nothing chosen, a word
/// to write over.
fn around(text: &str, a: usize, b: usize, mark: &str, sample: &str) -> (String, (usize, usize)) {
    // (Spaces at the ends stay outside the marks: "**word **" isn't bold.)
    let inner = &text[a..b];
    let a = a + (inner.len() - inner.trim_start().len());
    let b = b - (inner.len() - inner.trim_end().len());
    let (a, b) = if a > b { (b, b) } else { (a, b) };
    let m = mark.len();
    let c = mark.chars().next().unwrap_or('*');
    // The marks are there, just outside what is chosen. (One star is italic only beside one star or three:
    // two are bold.)
    let fits = |n: usize| if mark == "*" { n == 1 || n >= 3 } else { n >= m };
    if fits(run_before(text, a, c)) && fits(run_after(text, b, c)) {
        let new = format!("{}{}{}", &text[..a - m], &text[a..b], &text[b + m..]);
        return (new, (a - m, b - m));
    }
    // Or inside it.
    let inner = &text[a..b];
    if inner.len() >= 2 * m + 1 && inner.starts_with(mark) && inner.ends_with(mark) && (mark != "*" || (!inner.starts_with("**") || inner.starts_with("***"))) {
        let new = format!("{}{}{}", &text[..a], &inner[m..inner.len() - m], &text[b..]);
        return (new, (a, b - 2 * m));
    }
    let body = if inner.is_empty() { sample } else { inner };
    let new = format!("{}{mark}{body}{mark}{}", &text[..a], &text[b..]);
    (new, (a + m, a + m + body.len()))
}

/// The lines what is chosen is on: where the first begins and the last ends.
fn lines_of(text: &str, a: usize, b: usize) -> (usize, usize) {
    // (Chosen up to the start of a line: that line isn't one of them.)
    let b = if b > a && text[..b].ends_with('\n') { b - 1 } else { b };
    let start = text[..a].rfind('\n').map(|i| i + 1).unwrap_or(0);
    let end = text[b..].find('\n').map(|i| b + i).unwrap_or(text.len());
    (start, end)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Listed {
    No,
    Bullet,
    Number,
    Task,
}

/// A line as its indent, the list mark it has, and the rest.
fn unlisted(line: &str) -> (&str, Listed, &str) {
    let rest = line.trim_start_matches([' ', '\t']);
    let indent = &line[..line.len() - rest.len()];
    for mark in ["- [ ] ", "- [x] ", "- [X] ", "* [ ] ", "* [x] "] {
        if let Some(r) = rest.strip_prefix(mark) {
            return (indent, Listed::Task, r);
        }
    }
    for mark in ["- ", "* ", "+ "] {
        if let Some(r) = rest.strip_prefix(mark) {
            return (indent, Listed::Bullet, r);
        }
    }
    let digits = rest.chars().take_while(|c| c.is_ascii_digit()).count();
    if digits > 0 && digits < 10 {
        for mark in [". ", ") "] {
            if let Some(r) = rest[digits..].strip_prefix(mark) {
                return (indent, Listed::Number, r);
            }
        }
    }
    (indent, Listed::No, rest)
}

/// A heading line as its level and the rest.
fn unheaded(line: &str) -> (usize, &str) {
    let n = line.chars().take_while(|c| *c == '#').count();
    match line[n..].strip_prefix(' ') {
        Some(rest) if (1..=6).contains(&n) => (n, rest),
        _ if (1..=6).contains(&n) && line.len() == n => (n, ""),
        _ => (0, line),
    }
}

/// A mark before each chosen line; taken away when every one has it already.
fn before_lines(text: &str, a: usize, b: usize, tool: Tool) -> (String, (usize, usize)) {
    let (start, end) = lines_of(text, a, b);
    let lines: Vec<&str> = text[start..end].split('\n').collect();
    let one = lines.len() == 1;
    // (Empty lines between chosen lines stay empty.)
    let counts = |l: &str| one || !l.trim().is_empty();
    let new_lines: Vec<String> = match tool {
        Tool::Heading(level) => {
            let level = level.clamp(1, 6) as usize;
            let all = lines.iter().filter(|l| counts(l)).all(|l| unheaded(l).0 == level);
            lines
                .iter()
                .map(|l| {
                    if !counts(l) {
                        return l.to_string();
                    }
                    let rest = unheaded(l).1;
                    if all {
                        rest.to_string()
                    } else {
                        format!("{} {rest}", "#".repeat(level))
                    }
                })
                .collect()
        }
        Tool::Quote => {
            let all = lines.iter().filter(|l| counts(l)).all(|l| l.starts_with('>'));
            lines
                .iter()
                .map(|l| {
                    if all {
                        let r = l.strip_prefix('>').unwrap_or(l);
                        r.strip_prefix(' ').unwrap_or(r).to_string()
                    } else if l.is_empty() {
                        ">".to_string()
                    } else {
                        format!("> {l}")
                    }
                })
                .collect()
        }
        _ => {
            let want = match tool {
                Tool::Numbers => Listed::Number,
                Tool::Tasks => Listed::Task,
                _ => Listed::Bullet,
            };
            let all = lines.iter().filter(|l| counts(l)).all(|l| unlisted(l).1 == want);
            let mut n = 0;
            lines
                .iter()
                .map(|l| {
                    if !counts(l) {
                        return l.to_string();
                    }
                    let (indent, _, rest) = unlisted(l);
                    if all {
                        return format!("{indent}{rest}");
                    }
                    n += 1;
                    match want {
                        Listed::Number => format!("{indent}{n}. {rest}"),
                        Listed::Task => format!("{indent}- [ ] {rest}"),
                        _ => format!("{indent}- {rest}"),
                    }
                })
                .collect()
        }
    };
    let block = new_lines.join("\n");
    let new = format!("{}{block}{}", &text[..start], &text[end..]);
    // One line with nothing chosen: the cursor goes to its end, to write on. Else the lines stay chosen.
    let chosen = if a == b { (start + block.len(), start + block.len()) } else { (start, start + block.len()) };
    (new, chosen)
}

fn link(text: &str, a: usize, b: usize) -> (String, (usize, usize)) {
    const ADDRESS: &str = "https://";
    let inner = &text[a..b];
    // (What stands where the words of the link go.)
    let word = t("text");
    if inner.is_empty() {
        let new = format!("{}[{word}]({ADDRESS}){}", &text[..a], &text[b..]);
        return (new, (a + 1, a + 1 + word.len()));
    }
    // (Something that is an address already: that is where the link leads, and its words are to write.)
    if inner.starts_with("http://") || inner.starts_with("https://") {
        let new = format!("{}[{word}]({inner}){}", &text[..a], &text[b..]);
        return (new, (a + 1, a + 1 + word.len()));
    }
    let new = format!("{}[{inner}]({ADDRESS}){}", &text[..a], &text[b..]);
    let at = a + 1 + inner.len() + 2;
    (new, (at, at + ADDRESS.len()))
}

fn code_block(text: &str, a: usize, b: usize) -> (String, (usize, usize)) {
    let inner = &text[a..b];
    let body = if inner.is_empty() { t("code") } else { inner.trim_end_matches('\n') };
    let before = if a == 0 || text[..a].ends_with('\n') { "" } else { "\n" };
    let after = if text[b..].is_empty() || text[b..].starts_with('\n') { "" } else { "\n" };
    let new = format!("{}{before}```\n{body}\n```{after}{}", &text[..a], &text[b..]);
    let at = a + before.len() + 4;
    (new, (at, at + body.len()))
}

/// A table of `rows` empty rows under a heading row, and the first heading's words (to choose them).
fn table(rows: usize, cols: usize) -> (String, String) {
    let (rows, cols) = (rows.clamp(1, 50), cols.clamp(1, 20));
    let heads: Vec<String> = (1..=cols).map(|c| tf("Column {n}", &[("n", &c)])).collect();
    let line = |cells: Vec<String>| format!("| {} |", cells.join(" | "));
    let mut out = vec![line(heads.clone()), line(heads.iter().map(|h| "-".repeat(h.chars().count())).collect())];
    for _ in 0..rows {
        out.push(line(heads.iter().map(|h| " ".repeat(h.chars().count())).collect()));
    }
    (out.join("\n"), heads[0].clone())
}

/// Puts a block of its own (a table, a line) under the line the cursor is on, with an empty line on each side.
/// `choose`: words inside the block to choose; else the cursor goes under it.
fn put_block(text: &str, at: usize, block: &str, choose: Option<String>) -> (String, (usize, usize)) {
    let (_, end) = lines_of(text, at, at);
    let (head, tail) = (&text[..end], &text[end..]);
    let before = if head.trim().is_empty() {
        ""
    } else if head.ends_with("\n\n") {
        ""
    } else if head.ends_with('\n') {
        "\n"
    } else {
        "\n\n"
    };
    // (On an empty line of its own the block takes that line.)
    let head = if head.trim().is_empty() { "" } else { head };
    let after = if tail.starts_with("\n\n") {
        ""
    } else if tail.starts_with('\n') || tail.is_empty() {
        "\n"
    } else {
        "\n\n"
    };
    let new = format!("{head}{before}{block}{after}{tail}");
    let from = head.len() + before.len();
    let chosen = match choose.and_then(|w| block.find(&w).map(|i| (from + i, from + i + w.len()))) {
        Some(c) => c,
        None => {
            let under = (from + block.len() + 1).min(new.len());
            (under, under)
        }
    };
    (new, chosen)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The text with what is chosen between [ and ].
    fn shown(text: &str, chosen: (usize, usize)) -> String {
        let (a, b) = (byte_of(text, chosen.0), byte_of(text, chosen.1));
        format!("{}[{}]{}", &text[..a], &text[a..b], &text[b..])
    }

    /// Does the tool to a text written with [ and ] around what is chosen.
    fn run(marked: &str, tool: Tool) -> String {
        let a = marked.find('[').unwrap();
        let b = marked.find(']').unwrap() - 1;
        let text = marked.replacen('[', "", 1).replacen(']', "", 1);
        let (new, chosen) = apply(&text, (chars_to(&text, a), chars_to(&text, b)), tool);
        shown(&new, chosen)
    }

    #[test]
    fn marks_go_around_what_is_chosen_and_come_off_again() {
        assert_eq!(run("a [word] b", Tool::Bold), "a **[word]** b");
        assert_eq!(run("a **[word]** b", Tool::Bold), "a [word] b");
        assert_eq!(run("a [**word**] b", Tool::Bold), "a [word] b");
        assert_eq!(run("a [] b", Tool::Bold), "a **[bold text]** b");
        assert_eq!(run("a [word ]b", Tool::Italic), "a *[word]* b");
        assert_eq!(run("a *[word]* b", Tool::Italic), "a [word] b");
        // Bold isn't italic: it gets italic too, and loses only that again.
        assert_eq!(run("a **[word]** b", Tool::Italic), "a ***[word]*** b");
        assert_eq!(run("a ***[word]*** b", Tool::Italic), "a **[word]** b");
        assert_eq!(run("[x]", Tool::Strike), "~~[x]~~");
        assert_eq!(run("say [ls -l]", Tool::Code), "say `[ls -l]`");
        // Letters of more than one byte are counted as one.
        assert_eq!(run("één [twee] drie", Tool::Bold), "één **[twee]** drie");
    }

    #[test]
    fn marks_go_before_the_chosen_lines() {
        assert_eq!(run("Ti[]tle\nmore", Tool::Heading(2)), "## Title[]\nmore");
        assert_eq!(run("## Ti[]tle", Tool::Heading(2)), "Title[]");
        assert_eq!(run("# Ti[]tle", Tool::Heading(3)), "### Title[]");
        assert_eq!(run("[one\ntwo]\nthree", Tool::Bullets), "[- one\n- two]\nthree");
        assert_eq!(run("[- one\n- two]", Tool::Bullets), "[one\ntwo]");
        assert_eq!(run("[- one\n\n- two]", Tool::Numbers), "[1. one\n\n2. two]");
        // (Written out: these hold the brackets the other checks mark what is chosen with.)
        assert_eq!(apply("  1. one", (2, 8), Tool::Tasks), ("  - [ ] one".to_string(), (0, 11)));
        assert_eq!(apply("- [x] one", (0, 9), Tool::Tasks), ("one".to_string(), (0, 3)));
        // Chosen up to the start of the next line: that line stays as it is.
        assert_eq!(run("[one\n]two", Tool::Quote), "[> one]\ntwo");
        assert_eq!(run("[> one\n> two]", Tool::Quote), "[one\ntwo]");
        assert_eq!(run("[]", Tool::Bullets), "- []");
    }

    #[test]
    fn links_code_tables_and_lines_are_put_in() {
        assert_eq!(run("see [here] now", Tool::Link), "see [here]([https://]) now");
        assert_eq!(run("see [] now", Tool::Link), "see [[text]](https://) now");
        assert_eq!(run("[https://example.com/a]", Tool::Link), "[[text]](https://example.com/a)");
        assert_eq!(run("a\n[x = 1]\nb", Tool::CodeBlock), "a\n```\n[x = 1]\n```\nb");
        assert_eq!(run("say []", Tool::CodeBlock), "say \n```\n[code]\n```");
        assert_eq!(
            run("Intro[]\nNext", Tool::Table(2, 2)),
            "Intro\n\n| [Column 1] | Column 2 |\n| -------- | -------- |\n|          |          |\n|          |          |\n\nNext"
        );
        assert_eq!(run("[]", Tool::Table(1, 1)), "| [Column 1] |\n| -------- |\n|          |\n");
        assert_eq!(run("a[]\n\nb", Tool::Rule), "a\n\n---\n[]\nb");
    }

    #[test]
    fn a_table_put_in_is_read_as_a_table() {
        let (text, _) = apply("Intro", (5, 5), Tool::Table(3, 4));
        let blocks = crate::markdown::parse(&text);
        assert!(matches!(&blocks[1], crate::markdown::Block::Table { head, rows, .. } if head.len() == 4 && rows.len() == 3));
    }
}
