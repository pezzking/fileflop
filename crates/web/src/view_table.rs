//! A CSV or TSV file looked at as a table (plan 056): the separator guessed, quotes read as CSV has them, the
//! first row as the head, a click on a head sorts (as numbers when every value of the column is one), a filter
//! that keeps the rows holding what is typed, and only the rows in view drawn. Everything read is untrusted:
//! rows and columns are counted and capped, nothing is sliced where a letter could be cut.

use crate::lang::{t, tf, tn, tnf};
use crate::theme::{font, mix, Pal};
use crate::widgets::{elided, find_field};
use eframe::egui::{self, Align2, CornerRadius, Pos2, Rect, ScrollArea, Sense, Stroke, StrokeKind, Ui};

/// Columns shown, at most; more are left out (and said).
pub const MOST_COLUMNS: usize = 300;
/// Rows read, at most (the text is at most the viewer's 300 KB, so this is rarely reached).
pub const MOST_ROWS: usize = 200_000;
const ROW_H: f32 = 28.0;

/// What was read from the file.
#[derive(Debug, Clone, PartialEq)]
pub struct Grid {
    pub head: Vec<String>,
    pub rows: Vec<Vec<String>>,
    /// Only the first rows: the file goes on past what was read.
    pub cut: bool,
    /// Some columns were left out (more than `MOST_COLUMNS`).
    pub narrowed: bool,
}

/// The separator of a CSV file: a tab for `.tsv`, else the one of comma, semicolon, tab and bar that splits the
/// first lines most evenly (a comma when none does).
pub fn guess_separator(text: &str, ext: &str) -> char {
    if ext == "tsv" {
        return '\t';
    }
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).take(20).collect();
    let mut best = (',', 0usize);
    for sep in [',', ';', '\t', '|'] {
        let counts: Vec<usize> = lines.iter().map(|l| count_outside_quotes(l, sep)).collect();
        let Some(&first) = counts.first() else { continue };
        if first == 0 {
            continue;
        }
        let even = counts.iter().filter(|&&c| c == first).count();
        let score = even * 1000 + first.min(999);
        if score > best.1 {
            best = (sep, score);
        }
    }
    best.0
}

fn count_outside_quotes(line: &str, sep: char) -> usize {
    let mut inside = false;
    let mut n = 0;
    for c in line.chars() {
        if c == '"' {
            inside = !inside;
        } else if c == sep && !inside {
            n += 1;
        }
    }
    n
}

/// Reads CSV: fields split by `sep`, a field in double quotes may hold the separator, line ends and `""` for a
/// quote. Lines end with `\n`, `\r\n` or `\r`; empty lines are skipped. `cut`: the text is only the start of
/// the file, so its last row may be half and is left out. Short rows are filled up, long ones widen the table.
pub fn parse(text: &str, sep: char, cut: bool) -> Grid {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut records: Vec<Vec<String>> = Vec::new();
    let mut record: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut chars = text.chars().peekable();
    let mut at_start = true; // at the start of a field
    let mut quoted = false; // inside quotes
    let mut stopped = false; // MOST_ROWS reached
    let mut narrowed = false;
    let push_field = |record: &mut Vec<String>, field: &mut String, narrowed: &mut bool| {
        if record.len() < MOST_COLUMNS {
            record.push(std::mem::take(field));
        } else {
            field.clear();
            *narrowed = true;
        }
    };
    while let Some(c) = chars.next() {
        if quoted {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    field.push('"');
                } else {
                    quoted = false;
                }
            } else {
                field.push(c);
            }
            continue;
        }
        if c == '"' && at_start {
            quoted = true;
            at_start = false;
        } else if c == sep {
            push_field(&mut record, &mut field, &mut narrowed);
            at_start = true;
        } else if c == '\n' || c == '\r' {
            if c == '\r' && chars.peek() == Some(&'\n') {
                chars.next();
            }
            push_field(&mut record, &mut field, &mut narrowed);
            let blank = record.len() == 1 && record[0].is_empty();
            if !blank {
                records.push(std::mem::take(&mut record));
                if records.len() > MOST_ROWS {
                    stopped = true;
                    break;
                }
            }
            record.clear();
            at_start = true;
        } else {
            field.push(c);
            at_start = false;
        }
    }
    // The last line, without a line end: whole unless the file was cut (then it may be half, or a quote open).
    if !stopped {
        let half = cut || quoted;
        if !field.is_empty() || !record.is_empty() {
            push_field(&mut record, &mut field, &mut narrowed);
            let blank = record.len() == 1 && record[0].is_empty();
            if !blank && !half {
                records.push(record);
            }
        }
        // (A file cut right after a line end: its last whole line is whole.)
    }
    let mut cut = cut || stopped;
    if stopped {
        records.truncate(MOST_ROWS + 1);
    }
    if records.is_empty() {
        return Grid { head: Vec::new(), rows: Vec::new(), cut, narrowed };
    }
    let head = records.remove(0);
    let width = records.iter().map(Vec::len).chain(std::iter::once(head.len())).max().unwrap_or(0);
    let mut head = head;
    head.resize(width, String::new());
    for r in &mut records {
        r.resize(width, String::new());
    }
    if quoted && !cut {
        // (A quote never closed: the file is broken there; what came before is shown.)
        cut = true;
    }
    Grid { head, rows: records, cut, narrowed }
}

/// A value read as a number, when it is one: `12`, `-3.5`, `1e3`, `12 %`, `1,234.5`, `3,5` (a decimal comma).
pub fn number(s: &str) -> Option<f64> {
    let s = s.trim();
    let s = s.strip_suffix('%').map(str::trim_end).unwrap_or(s);
    if s.is_empty() || !s.chars().any(|c| c.is_ascii_digit()) || !s.chars().all(|c| c.is_ascii_digit() || matches!(c, '+' | '-' | '.' | ',' | 'e' | 'E')) {
        return None;
    }
    let plain: String = if s.contains('.') && s.contains(',') {
        s.chars().filter(|&c| c != ',').collect()
    } else if s.matches(',').count() == 1 {
        s.replace(',', ".")
    } else {
        s.to_string()
    };
    plain.parse::<f64>().ok().filter(|v| v.is_finite())
}

/// Is every value of this column that isn't empty a number (and is there one)?
fn numeric(rows: &[Vec<String>], col: usize) -> bool {
    let mut any = false;
    for r in rows {
        let v = r.get(col).map(|s| s.trim()).unwrap_or("");
        if v.is_empty() {
            continue;
        }
        if number(v).is_none() {
            return false;
        }
        any = true;
    }
    any
}

/// The order of the rows sorted by a column: numbers as numbers, words without regard to capitals; empty
/// values last either way. A sort that keeps rows of the same value in their order.
pub fn sorted(rows: &[Vec<String>], col: usize, as_number: bool, down: bool) -> Vec<usize> {
    let mut idx: Vec<usize> = (0..rows.len()).collect();
    let cell = |i: usize| rows[i].get(col).map(|s| s.trim()).unwrap_or("");
    if as_number {
        let keys: Vec<Option<f64>> = (0..rows.len()).map(|i| number(cell(i))).collect();
        idx.sort_by(|&a, &b| match (keys[a], keys[b]) {
            (Some(x), Some(y)) => if down { y.total_cmp(&x) } else { x.total_cmp(&y) },
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => std::cmp::Ordering::Equal,
        });
    } else {
        let keys: Vec<String> = (0..rows.len()).map(|i| cell(i).to_lowercase()).collect();
        idx.sort_by(|&a, &b| match (keys[a].is_empty(), keys[b].is_empty()) {
            (false, false) => if down { keys[b].cmp(&keys[a]) } else { keys[a].cmp(&keys[b]) },
            (false, true) => std::cmp::Ordering::Less,
            (true, false) => std::cmp::Ordering::Greater,
            (true, true) => std::cmp::Ordering::Equal,
        });
    }
    idx
}

/// The table on screen: what was read, how it is sorted and filtered, and the widths of its columns.
pub struct Table {
    pub grid: Grid,
    numeric: Vec<bool>,
    widths: Vec<f32>,
    /// The column sorted by, and whether downwards.
    sort: Option<(usize, bool)>,
    pub filter: String,
    /// The rows shown, in their order.
    shown: Vec<usize>,
    /// The filter the rows shown were found with.
    shown_for: String,
}

impl Table {
    pub fn new(grid: Grid) -> Table {
        let cols = grid.head.len();
        let numeric: Vec<bool> = (0..cols).map(|c| numeric(&grid.rows, c)).collect();
        // (Sized by the longest value among the first rows, within bounds: a long note doesn't take the screen.)
        let widths = (0..cols)
            .map(|c| {
                let longest = std::iter::once(&grid.head).chain(grid.rows.iter().take(400)).map(|r| r.get(c).map(|s| s.chars().count()).unwrap_or(0)).max().unwrap_or(0);
                (longest as f32 * 7.4 + 30.0).clamp(64.0, 340.0)
            })
            .collect();
        let shown = (0..grid.rows.len()).collect();
        Table { grid, numeric, widths, sort: None, filter: String::new(), shown, shown_for: String::new() }
    }

    fn refresh(&mut self) {
        let mut order = match self.sort {
            Some((c, down)) => sorted(&self.grid.rows, c, self.numeric.get(c).copied().unwrap_or(false), down),
            None => (0..self.grid.rows.len()).collect(),
        };
        let needle = self.filter.trim().to_lowercase();
        if !needle.is_empty() {
            order.retain(|&i| self.grid.rows[i].iter().any(|v| v.to_lowercase().contains(&needle)));
        }
        self.shown = order;
        self.shown_for = self.filter.clone();
    }

    fn sort_by(&mut self, col: usize) {
        self.sort = match self.sort {
            Some((c, false)) if c == col => Some((col, true)),
            Some((c, true)) if c == col => None,
            _ => Some((col, false)),
        };
        self.refresh();
    }
}

/// Draws the table in `area`. Gives back a value clicked (to be copied).
pub fn show(ui: &mut Ui, area: Rect, table: &mut Table, pal: &Pal) -> Option<String> {
    if table.shown_for != table.filter {
        table.refresh();
    }
    ui.painter().rect(area, CornerRadius::same(14), pal.card, Stroke::new(1.0, pal.border), StrokeKind::Inside);
    let inner = area.shrink2(egui::vec2(14.0, 12.0));
    // The line above the table: the filter, and how many rows.
    let top = Rect::from_min_size(inner.min, egui::vec2(inner.width(), 34.0));
    let mut line = ui.new_child(egui::UiBuilder::new().max_rect(top).layout(egui::Layout::left_to_right(egui::Align::Center)));
    let all = table.grid.rows.len();
    let count = if table.shown.len() == all {
        if table.grid.cut {
            tn(all, "The first row", "The first {n} rows")
        } else {
            tn(all, "1 row", "{n} rows")
        }
    } else {
        tnf(all, "{shown} of 1 row", "{shown} of {n} rows", &[("shown", &table.shown.len())])
    };
    let count_w = crate::widgets::text_width(line.painter(), &count, font(12.5)) + 8.0;
    let field_w = (inner.width() - count_w - 16.0).clamp(80.0, 300.0);
    find_field(&mut line, &mut table.filter, t("Filter rows"), field_w);
    if inner.width() - field_w - 16.0 >= count_w {
        line.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(egui::RichText::new(&count).font(font(12.5)).color(pal.subtle));
        });
    }
    let mut body = Rect::from_min_max(Pos2::new(inner.min.x, top.max.y + 8.0), inner.max);
    if table.grid.cut || table.grid.narrowed {
        let words = if table.grid.narrowed { tf("Only the first {n} columns are shown.", &[("n", &MOST_COLUMNS)]) } else { t("The file is longer: only its first rows are shown.").to_string() };
        let g = elided(ui.painter(), &words, font(12.0), pal.faint, body.width());
        ui.painter().galley(Pos2::new(body.min.x, body.max.y - g.size().y), g, pal.faint);
        body.max.y -= 22.0;
    }
    let cols = table.grid.head.len();
    let digits = (all.max(1) as f32).log10().floor() + 1.0;
    let lead = 18.0 + digits * 7.5;
    let total_w = lead + table.widths.iter().sum::<f32>();
    let mut clicked = None;
    let mut sort_col = None;
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(body));
    let rows_n = table.shown.len();
    ScrollArea::both().id_salt("csv-table").auto_shrink([false, false]).show_viewport(&mut child, |ui, view| {
        let size = egui::vec2(total_w.max(ui.available_width()), ROW_H * (rows_n as f32 + 1.0) + 4.0);
        let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
        let origin = rect.min;
        let p = ui.painter();
        let first = ((view.min.y / ROW_H).floor() as isize - 1).max(0) as usize;
        let last = (((view.max.y / ROW_H).ceil() as usize) + 1).min(rows_n);
        let stripe = mix(pal.card, pal.raised, 0.6);
        let cell_font = font(13.0);
        // The columns in view: from where to where.
        let mut xs = Vec::with_capacity(cols);
        let mut x = lead;
        for w in &table.widths {
            xs.push(x);
            x += w;
        }
        let in_view = |c: usize| xs[c] + table.widths[c] >= view.min.x && xs[c] <= view.max.x;
        for (n, &row_i) in table.shown.iter().enumerate().take(last).skip(first) {
            let y = origin.y + ROW_H * (n as f32 + 1.0);
            let row_rect = Rect::from_min_size(Pos2::new(origin.x, y), egui::vec2(size.x, ROW_H));
            if n % 2 == 1 {
                p.rect_filled(row_rect, CornerRadius::ZERO, stripe);
            }
            p.text(Pos2::new(origin.x + lead - 10.0, row_rect.center().y), Align2::RIGHT_CENTER, (row_i + 1).to_string(), font(11.5), pal.faint);
            let row = &table.grid.rows[row_i];
            for c in (0..cols).filter(|&c| in_view(c)) {
                let v = row.get(c).map(String::as_str).unwrap_or("");
                if v.is_empty() {
                    continue;
                }
                // (A value of many lines shows its first, with an ellipsis.)
                let one_line: String = if v.contains(['\n', '\r']) { format!("{} …", v.lines().next().unwrap_or("")) } else { v.to_string() };
                let g = elided(p, &one_line, cell_font.clone(), pal.text, table.widths[c] - 18.0);
                let gx = if table.numeric[c] { origin.x + xs[c] + table.widths[c] - 10.0 - g.size().x } else { origin.x + xs[c] + 8.0 };
                p.galley(Pos2::new(gx, row_rect.center().y - g.size().y / 2.0), g, pal.text);
            }
        }
        // A click on a value copies it.
        if resp.clicked() {
            if let Some(at) = resp.interact_pointer_pos() {
                let n = ((at.y - origin.y) / ROW_H).floor() as isize - 1;
                let rx = at.x - origin.x;
                if n >= 0 && (n as usize) < rows_n && at.y > origin.y + view.min.y + ROW_H {
                    if let Some(c) = (0..cols).find(|&c| rx >= xs[c] && rx < xs[c] + table.widths[c]) {
                        let v = table.grid.rows[table.shown[n as usize]].get(c).cloned().unwrap_or_default();
                        if !v.is_empty() {
                            clicked = Some(v);
                        }
                    }
                }
            }
        }
        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        // The head stays at the top while the rows scroll under it.
        let hy = origin.y + view.min.y;
        let head = Rect::from_min_size(Pos2::new(origin.x + view.min.x, hy), egui::vec2(view.width(), ROW_H));
        p.rect_filled(head, CornerRadius::ZERO, pal.raised);
        p.hline(head.x_range(), head.max.y, Stroke::new(1.0, pal.border));
        for c in (0..cols).filter(|&c| in_view(c)) {
            let cell = Rect::from_min_size(Pos2::new(origin.x + xs[c], hy), egui::vec2(table.widths[c], ROW_H));
            let r = ui.interact(cell, ui.scope_id().with(("csv-head", c)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            let p = ui.painter();
            if r.hovered() {
                p.rect_filled(cell, CornerRadius::ZERO, pal.hover);
            }
            let name = table.grid.head[c].trim();
            let name = if name.is_empty() { tf("Column {n}", &[("n", &(c + 1))]) } else { name.to_string() };
            let sorted_here = table.sort.filter(|(s, _)| *s == c);
            let room = table.widths[c] - 18.0 - if sorted_here.is_some() { 14.0 } else { 0.0 };
            let g = elided(p, &name, font(12.5), pal.subtle, room);
            let gw = g.size().x;
            let gx = if table.numeric[c] { cell.max.x - 10.0 - gw - if sorted_here.is_some() { 14.0 } else { 0.0 } } else { cell.min.x + 8.0 };
            p.galley(Pos2::new(gx, cell.center().y - g.size().y / 2.0), g, pal.subtle);
            if let Some((_, down)) = sorted_here {
                // A small drawn arrow: up for rising, down for falling.
                let cx = gx + gw + 9.0;
                let cy = cell.center().y;
                let pts = if down { vec![Pos2::new(cx - 4.0, cy - 2.0), Pos2::new(cx + 4.0, cy - 2.0), Pos2::new(cx, cy + 3.0)] } else { vec![Pos2::new(cx - 4.0, cy + 2.0), Pos2::new(cx + 4.0, cy + 2.0), Pos2::new(cx, cy - 3.0)] };
                p.add(egui::Shape::convex_polygon(pts, pal.accent, Stroke::NONE));
            }
            if c > 0 {
                p.vline(cell.min.x, cell.y_range(), Stroke::new(1.0, pal.border));
            }
            if r.clicked() {
                sort_col = Some(c);
            }
        }
        if rows_n == 0 {
            p.text(Pos2::new(origin.x + view.min.x + 12.0, hy + ROW_H * 1.6), Align2::LEFT_CENTER, if all == 0 { t("Only a head row, no values.") } else { t("No row holds that.") }, font(13.0), pal.faint);
        }
    });
    if let Some(c) = sort_col {
        table.sort_by(c);
    }
    clicked
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(g: &Grid) -> Vec<Vec<&str>> {
        g.rows.iter().map(|r| r.iter().map(String::as_str).collect()).collect()
    }

    #[test]
    fn quotes_hold_separators_line_ends_and_quotes() {
        let g = parse("name,note\r\n\"Smith, Alice\",\"said \"\"hi\"\"\nand left\"\nBob,plain\n", ',', false);
        assert_eq!(g.head, ["name", "note"]);
        assert_eq!(rows(&g), [vec!["Smith, Alice", "said \"hi\"\nand left"], vec!["Bob", "plain"]]);
        assert!(!g.cut);
    }

    #[test]
    fn the_separator_is_guessed() {
        assert_eq!(guess_separator("a;b;c\n1;2,5;3\n4;5;6\n", "csv"), ';');
        assert_eq!(guess_separator("a,b,c\n1,2,3\n", "csv"), ',');
        assert_eq!(guess_separator("a\tb\n1\t2\n", "csv"), '\t');
        assert_eq!(guess_separator("a,b\n", "tsv"), '\t');
        assert_eq!(guess_separator("\"x;y\",b\n\"1;2\",3\n", "csv"), ',');
        assert_eq!(guess_separator("", "csv"), ',');
        assert_eq!(guess_separator("one column\nonly\n", "csv"), ',');
    }

    #[test]
    fn ragged_rows_are_filled_and_blank_lines_skipped() {
        let g = parse("a,b\n1\n\n1,2,3\n", ',', false);
        assert_eq!(g.head, ["a", "b", ""]);
        assert_eq!(rows(&g), [vec!["1", "", ""], vec!["1", "2", "3"]]);
    }

    #[test]
    fn a_cut_file_leaves_its_half_row_out() {
        let g = parse("a,b\n1,2\n3,4", ',', true);
        assert_eq!(rows(&g), [vec!["1", "2"]]);
        assert!(g.cut);
        // Whole without a last line end:
        assert_eq!(rows(&parse("a,b\n1,2\n3,4", ',', false)).len(), 2);
        // A quote never closed: what came before.
        let g = parse("a,b\n1,2\n\"open,3\n", ',', false);
        assert_eq!(rows(&g), [vec!["1", "2"]]);
        assert!(g.cut);
    }

    #[test]
    fn broken_and_odd_input_never_panics() {
        for text in ["", "\"", "\"\"\"", ",,,\n,,,", "\u{feff}a,b\n1,2", "é,ü\n\"ñ\"x,y", "\r\r\r", "a\n\"b", "\"a\"b\"c\",d"] {
            let _ = parse(text, ',', false);
            let _ = parse(text, ',', true);
            let _ = guess_separator(text, "csv");
        }
        assert_eq!(parse("\u{feff}a,b\n1,2", ',', false).head, ["a", "b"]);
        let wide: String = (0..1000).map(|i| i.to_string()).collect::<Vec<_>>().join(",");
        let g = parse(&format!("{wide}\n{wide}\n"), ',', false);
        assert_eq!(g.head.len(), MOST_COLUMNS);
        assert!(g.narrowed);
    }

    #[test]
    fn numbers_sort_as_numbers_and_words_without_capitals() {
        let g = parse("item,price\nb,10\nA,9.5\nc,\nd,100\n", ',', false);
        assert!(numeric(&g.rows, 1));
        assert!(!numeric(&g.rows, 0));
        let order: Vec<&str> = sorted(&g.rows, 1, true, false).into_iter().map(|i| g.rows[i][0].as_str()).collect();
        assert_eq!(order, ["A", "b", "d", "c"]);
        let order: Vec<&str> = sorted(&g.rows, 1, true, true).into_iter().map(|i| g.rows[i][0].as_str()).collect();
        assert_eq!(order, ["d", "b", "A", "c"]);
        let order: Vec<&str> = sorted(&g.rows, 0, false, false).into_iter().map(|i| g.rows[i][0].as_str()).collect();
        assert_eq!(order, ["A", "b", "c", "d"]);
        assert_eq!(number("1,234.5"), Some(1234.5));
        assert_eq!(number("3,5"), Some(3.5));
        assert_eq!(number(" 12 % "), Some(12.0));
        assert_eq!(number("inf"), None);
        assert_eq!(number("NaN"), None);
        assert_eq!(number("1e999"), None);
        assert_eq!(number("12abc"), None);
    }

    #[test]
    fn the_filter_keeps_matching_rows_and_sorting_goes_round() {
        let mut tb = Table::new(parse("name,city\nAlice,Oslo\nBob,Lima\nCarol,OSLO\n", ',', false));
        tb.filter = "oslo".into();
        tb.refresh();
        assert_eq!(tb.shown, [0, 2]);
        tb.sort_by(0);
        tb.sort_by(0);
        assert_eq!(tb.shown, [2, 0]);
        tb.sort_by(0);
        assert_eq!(tb.sort, None);
    }
}
