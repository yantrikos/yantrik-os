//! Selecting text with the mouse, and the text a selection copies (#1652).
//!
//! A selection belongs to the text, not to the screen: its ends are a *line counted from the top
//! of the scrollback* and a column, so scrolling back moves the highlight with its lines. It is
//! kept with a fingerprint of the lines it covers, and is dropped the moment they change (new
//! output over them, the screen cleared, an application switching screens) or the pane is
//! resized. When the history is full its oldest lines fall off the top, which moves every line
//! number: the fingerprint then no longer matches and the selection goes, as for any change.
//!
//! The functions at the top are pure: they work on a [`Grid`], plain rows of cells that
//! [`read`] copies out of a `vt100` screen. [`Selection`] is the state of one pane's mouse
//! gesture. Nothing here knows of the window, the model or a shell, and nothing runs on a timer.

use std::hash::{Hash, Hasher};

/// A cell of the text: a line counted from the top of the scrollback, and a column.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Pos {
    pub line: usize,
    pub col: u16,
}

/// From `start` to `end`, both cells included, in reading order (`start <= end`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Span {
    pub start: Pos,
    pub end: Pos,
}

impl Span {
    /// The span between two cells, whichever comes first.
    pub fn between(a: Pos, b: Pos) -> Span {
        if a <= b {
            Span { start: a, end: b }
        } else {
            Span { start: b, end: a }
        }
    }

    fn union(self, other: Span) -> Span {
        Span { start: self.start.min(other.start), end: self.end.max(other.end) }
    }
}

/// One cell as the text sees it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cell {
    /// What is drawn there; empty for a blank cell.
    pub text: String,
    /// The first half of a wide character.
    pub wide: bool,
    /// The second half of a wide character: it has no text of its own.
    pub tail: bool,
}

/// One line of the screen or of the history.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Row {
    pub cells: Vec<Cell>,
    /// The text goes on in the next line (it was soft-wrapped, not ended).
    pub wrapped: bool,
}

/// Some lines of the history, from line number `first`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Grid {
    pub first: usize,
    pub cols: u16,
    pub rows: Vec<Row>,
}

impl Grid {
    fn row(&self, line: usize) -> Option<&Row> {
        line.checked_sub(self.first).and_then(|i| self.rows.get(i))
    }

    fn wrapped(&self, line: usize) -> bool {
        self.row(line).is_some_and(|r| r.wrapped)
    }

    fn cell(&self, p: Pos) -> Option<&Cell> {
        self.row(p.line).and_then(|r| r.cells.get(usize::from(p.col)))
    }

    fn last(&self) -> usize {
        (self.first + self.rows.len()).saturating_sub(1)
    }
}

/// What a double press selects, and what a drag after it moves by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    Cell,
    Word,
    Line,
}

fn is_blank(c: &Cell) -> bool {
    c.text.trim().is_empty()
}

/// A word is what a double press on a path, an address or an identifier should take whole.
fn word_char(c: char) -> bool {
    c.is_alphanumeric() || "_-./~:@%+=#,?&\\".contains(c)
}

/// 0 blank, 1 word, 2 any other single mark.
fn class(c: &Cell) -> u8 {
    if is_blank(c) {
        0
    } else if c.text.chars().all(word_char) {
        1
    } else {
        2
    }
}

/// `span` with its ends moved so no wide character is cut in two.
fn whole(grid: &Grid, mut span: Span) -> Span {
    if grid.cell(span.start).is_some_and(|c| c.tail) && span.start.col > 0 {
        span.start.col -= 1;
    }
    if grid.cell(span.end).is_some_and(|c| c.wide) {
        span.end.col = (span.end.col + 1).min(grid.cols.saturating_sub(1));
    }
    span
}

/// The word under `p`: the run of cells of the same class in its line.
pub fn word_at(grid: &Grid, p: Pos) -> Span {
    let Some(row) = grid.row(p.line) else {
        return Span { start: p, end: p };
    };
    let at = usize::from(p.col).min(row.cells.len().saturating_sub(1));
    let Some(here) = row.cells.get(at) else {
        return Span { start: p, end: p };
    };
    // A tail is its wide character's own: the word is looked for from its first half.
    let at = if here.tail { at.saturating_sub(1) } else { at };
    let kind = class(&row.cells[at]);
    let (mut a, mut b) = (at, at);
    // A mark that is neither word nor blank stands alone.
    if kind != 2 {
        while a > 0 && class(&row.cells[a - 1]) == kind {
            a -= 1;
        }
        while b + 1 < row.cells.len() && class(&row.cells[b + 1]) == kind {
            b += 1;
        }
    }
    whole(grid, Span { start: Pos { line: p.line, col: a as u16 }, end: Pos { line: p.line, col: b as u16 } })
}

/// The whole logical line holding `p`: every row it is soft-wrapped over.
pub fn line_at(grid: &Grid, p: Pos) -> Span {
    let mut first = p.line;
    while first > grid.first && grid.wrapped(first - 1) {
        first -= 1;
    }
    let mut last = p.line;
    while last < grid.last() && grid.wrapped(last) {
        last += 1;
    }
    Span { start: Pos { line: first, col: 0 }, end: Pos { line: last, col: grid.cols.saturating_sub(1) } }
}

/// The text of `span`: rows that were soft-wrapped join without a break, the blanks that end a
/// row that was not are dropped, a wide character comes whole (once), and a row that ended is
/// ended by a line break.
pub fn text_of(grid: &Grid, span: Span) -> String {
    let mut out = String::new();
    let last_col = grid.cols.saturating_sub(1);
    for line in span.start.line..=span.end.line {
        let Some(row) = grid.row(line) else {
            continue;
        };
        let from = if line == span.start.line { span.start.col } else { 0 };
        let to = if line == span.end.line { span.end.col.min(last_col) } else { last_col };
        let mut piece = String::new();
        for c in row.cells.iter().skip(usize::from(from)).take(usize::from(to.saturating_sub(from)) + 1) {
            if c.tail {
                continue;
            }
            piece.push_str(if c.text.is_empty() { " " } else { &c.text });
        }
        if !row.wrapped {
            piece.truncate(piece.trim_end().len());
        }
        out.push_str(&piece);
        if !row.wrapped && line != span.end.line {
            out.push('\n');
        }
    }
    out
}

/// The rectangles that draw `span` on the lines in view: (row, first column, columns) for each
/// visible row it touches. `top` is the line number of the first row in view.
pub fn highlight(span: Span, top: usize, rows: u16, cols: u16) -> Vec<(u16, u16, u16)> {
    let mut out = Vec::new();
    for row in 0..rows {
        let line = top + usize::from(row);
        if line < span.start.line || line > span.end.line {
            continue;
        }
        let from = if line == span.start.line { span.start.col } else { 0 };
        let to = if line == span.end.line { span.end.col.min(cols.saturating_sub(1)) } else { cols.saturating_sub(1) };
        if to >= from {
            out.push((row, from, to - from + 1));
        }
    }
    out
}

// ── The screen side: reading rows out of a `vt100` screen, scrollback and all ──

/// How many lines the history holds above the screen.
pub fn history_len(screen: &mut vt100::Screen) -> usize {
    let saved = screen.scrollback();
    screen.set_scrollback(usize::MAX);
    let len = screen.scrollback();
    screen.set_scrollback(saved);
    len
}

/// The last line of the text, history then screen.
#[cfg(test)]
pub fn last_line(screen: &mut vt100::Screen) -> usize {
    history_len(screen) + usize::from(screen.size().0) - 1
}

/// Visits lines `from..=to` (clamped to what exists) with the screen's scrollback left as it was.
fn each_line(screen: &mut vt100::Screen, from: usize, to: usize, mut visit: impl FnMut(&vt100::Screen, u16, usize)) {
    let saved = screen.scrollback();
    let (rows, _) = screen.size();
    screen.set_scrollback(usize::MAX);
    let len = screen.scrollback();
    let to = to.min(len + usize::from(rows) - 1);
    let mut line = from;
    while line <= to {
        // The view that has `line` as its top row, or the live one if `line` is on the screen.
        let top = line.min(len);
        screen.set_scrollback(len - top);
        let mut row = line - top;
        while row < usize::from(rows) && line <= to {
            visit(screen, row as u16, line);
            line += 1;
            row += 1;
        }
    }
    screen.set_scrollback(saved);
}

/// Lines `from..=to` as a [`Grid`]. With `cells` false only which rows are wrapped is read.
pub fn read(screen: &mut vt100::Screen, from: usize, to: usize, cells: bool) -> Grid {
    let (_, cols) = screen.size();
    let mut grid = Grid { first: from, cols, rows: Vec::new() };
    each_line(screen, from, to, |screen, r, _| {
        let mut row = Row { cells: Vec::new(), wrapped: screen.row_wrapped(r) };
        if cells {
            for c in 0..cols {
                row.cells.push(match screen.cell(r, c) {
                    Some(cell) => Cell { text: cell.contents().to_string(), wide: cell.is_wide(), tail: cell.is_wide_continuation() },
                    None => Cell::default(),
                });
            }
        }
        grid.rows.push(row);
    });
    grid
}

/// A fingerprint of what lines `from..=to` say: their text and which are wrapped, not their
/// colours, so a cursor or a highlight moving does not change it.
pub fn print(screen: &mut vt100::Screen, from: usize, to: usize) -> u64 {
    let (_, cols) = screen.size();
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    let mut seen = 0usize;
    each_line(screen, from, to, |screen, r, _| {
        seen += 1;
        screen.row_wrapped(r).hash(&mut hasher);
        for c in 0..cols {
            if let Some(cell) = screen.cell(r, c) {
                (cell.contents(), cell.is_wide()).hash(&mut hasher);
            }
        }
    });
    (seen, from).hash(&mut hasher);
    hasher.finish()
}

/// One pane's selection: where the gesture began, what it selects by, and how it was when made.
#[derive(Clone, Debug)]
pub struct Selection {
    unit: Unit,
    /// The cell, word or line the press landed on: a drag extends from all of it.
    base: Span,
    /// What is selected, once there is something: a press without a drag selects nothing.
    span: Option<Span>,
    /// The fingerprint of the lines of `span`, and the screen's size, when it was made.
    print: u64,
    size: (u16, u16),
    /// The button is still down.
    pub dragging: bool,
}

impl Selection {
    /// A press on `p`: one press starts a selection that is empty until the pointer moves, two
    /// select the word and three the line.
    pub fn press(screen: &mut vt100::Screen, p: Pos, clicks: u8) -> Selection {
        let size = screen.size();
        let (unit, base) = match clicks {
            0 | 1 => (Unit::Cell, Span { start: p, end: p }),
            2 => (Unit::Word, word_at(&read(screen, p.line, p.line, true), p)),
            _ => (Unit::Line, line_at(&read(screen, 0, usize::MAX, false), p)),
        };
        let mut s = Selection { unit, base, span: None, print: 0, size, dragging: true };
        if unit != Unit::Cell {
            s.set(screen, base);
        }
        s
    }

    /// A selection of everything: the history and the screen, to the last line that says anything.
    pub fn all(screen: &mut vt100::Screen) -> Option<Selection> {
        let size = screen.size();
        let grid = read(screen, 0, usize::MAX, true);
        let last = grid.rows.iter().rposition(|r| r.cells.iter().any(|c| !is_blank(c)))?;
        let end = Pos { line: last, col: size.1.saturating_sub(1) };
        let mut s = Selection { unit: Unit::Cell, base: Span { start: Pos { line: 0, col: 0 }, end }, span: None, print: 0, size, dragging: false };
        s.set(screen, s.base);
        Some(s)
    }

    fn set(&mut self, screen: &mut vt100::Screen, span: Span) {
        self.span = Some(span);
        self.print = print(screen, span.start.line, span.end.line);
    }

    /// Whether the lines it covers are still what was selected, and the pane the size it was.
    pub fn holds(&self, screen: &mut vt100::Screen) -> bool {
        if screen.size() != self.size {
            return false;
        }
        match self.span {
            Some(s) => print(screen, s.start.line, s.end.line) == self.print,
            None => true,
        }
    }

    /// The pointer moved, button down, to `p`. Whether what is selected changed.
    pub fn drag(&mut self, screen: &mut vt100::Screen, p: Pos) -> bool {
        let moved = match self.unit {
            Unit::Cell => {
                if self.span.is_none() && p == self.base.start {
                    return false;
                }
                let grid = read(screen, self.base.start.line.min(p.line), self.base.start.line.max(p.line), true);
                whole(&grid, Span::between(self.base.start, p))
            }
            Unit::Word => self.base.union(word_at(&read(screen, p.line, p.line, true), p)),
            Unit::Line => self.base.union(line_at(&read(screen, 0, usize::MAX, false), p)),
        };
        if self.span == Some(moved) {
            return false;
        }
        self.set(screen, moved);
        true
    }

    /// The button came up. A press that never moved selected nothing: `false` says drop it.
    pub fn release(&mut self) -> bool {
        self.dragging = false;
        self.span.is_some()
    }

    pub fn span(&self) -> Option<Span> {
        self.span
    }

    /// What it copies; `None` when it holds nothing but blanks.
    pub fn text(&self, screen: &mut vt100::Screen) -> Option<String> {
        let span = self.span?;
        let text = text_of(&read(screen, span.start.line, span.end.line, true), span);
        (!text.is_empty()).then_some(text)
    }

    /// The rectangles that draw it on the rows in view, `top` being the line number of the first.
    pub fn rows(&self, top: usize, rows: u16, cols: u16) -> Vec<(u16, u16, u16)> {
        self.span.map(|s| highlight(s, top, rows, cols)).unwrap_or_default()
    }
}

/// How many presses in a row have landed on one cell: two within [`MULTI`] and one cell of each
/// other make a double press, three a triple. A pure function of when and where, so the window
/// keeps only the last press.
pub const MULTI: std::time::Duration = std::time::Duration::from_millis(400);

#[derive(Clone, Copy, Debug)]
pub struct LastPress {
    pub at: std::time::Instant,
    pub pane: i32,
    pub row: i32,
    pub col: i32,
    pub clicks: u8,
}

pub fn clicks(last: Option<LastPress>, at: std::time::Instant, pane: i32, row: i32, col: i32) -> u8 {
    match last {
        Some(l) if l.pane == pane && l.row == row && (l.col - col).abs() <= 1 && at.saturating_duration_since(l.at) <= MULTI => {
            if l.clicks >= 3 {
                1
            } else {
                l.clicks + 1
            }
        }
        _ => 1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(rows: u16, cols: u16, bytes: &str) -> vt100::Parser {
        let mut p = vt100::Parser::new(rows, cols, 1000);
        p.process(bytes.as_bytes());
        p
    }

    fn pos(line: usize, col: u16) -> Pos {
        Pos { line, col }
    }

    fn copied(p: &mut vt100::Parser, a: Pos, b: Pos) -> String {
        let span = Span::between(a, b);
        let g = read(p.screen_mut(), span.start.line, span.end.line, true);
        text_of(&g, span)
    }

    #[test]
    fn part_of_one_line() {
        let mut p = screen(4, 20, "hello world\r\nsecond");
        assert_eq!(copied(&mut p, pos(0, 6), pos(0, 10)), "world");
        assert_eq!(copied(&mut p, pos(0, 0), pos(0, 4)), "hello");
    }

    #[test]
    fn the_blanks_that_end_a_line_are_not_copied() {
        let mut p = screen(4, 20, "hi\r\nthere");
        assert_eq!(copied(&mut p, pos(0, 0), pos(0, 19)), "hi");
    }

    #[test]
    fn several_lines_keep_their_breaks() {
        let mut p = screen(4, 20, "one\r\ntwo\r\nthree");
        assert_eq!(copied(&mut p, pos(0, 1), pos(2, 2)), "ne\ntwo\nthr");
    }

    #[test]
    fn a_line_wrapped_by_the_terminal_is_one_line() {
        // 10 columns: the 25 characters take three rows and are one line.
        let mut p = screen(5, 10, "abcdefghijklmnopqrstuvwxy\r\nnext");
        assert_eq!(copied(&mut p, pos(0, 0), pos(2, 4)), "abcdefghijklmnopqrstuvwxy");
        assert_eq!(copied(&mut p, pos(0, 3), pos(3, 3)), "defghijklmnopqrstuvwxy\nnext");
    }

    #[test]
    fn a_wide_character_comes_whole_and_once() {
        let mut p = screen(3, 10, "a日本b");
        // Cells: a, 日, (tail), 本, (tail), b.
        assert_eq!(copied(&mut p, pos(0, 0), pos(0, 5)), "a日本b");
        assert_eq!(copied(&mut p, pos(0, 1), pos(0, 2)), "日");
        // A selection that ends or starts inside one is made whole.
        let grid = read(p.screen_mut(), 0, 0, true);
        let cut = whole(&grid, Span { start: pos(0, 2), end: pos(0, 3) });
        assert_eq!(cut, Span { start: pos(0, 1), end: pos(0, 4) });
        assert_eq!(text_of(&grid, cut), "日本");
    }

    #[test]
    fn a_wide_character_at_the_edge_is_not_cut() {
        // Nine columns hold four wide characters and a blank; the fifth starts the next row.
        // (`vt100` does not mark that row as wrapped, so the break stays: what the screen says.)
        let mut p = screen(4, 9, "日日日日日x");
        assert_eq!(copied(&mut p, pos(0, 0), pos(1, 2)), "日日日日\n日x");
        assert_eq!(copied(&mut p, pos(0, 6), pos(0, 8)), "日");
        let grid = read(p.screen_mut(), 0, 1, true);
        // The cell at the edge of the second row is the tail of the last wide character in it.
        let w = whole(&grid, Span { start: pos(0, 6), end: pos(0, 6) });
        assert_eq!(w.end.col, 7);
    }

    #[test]
    fn a_selection_made_backwards_is_the_same_selection() {
        let mut p = screen(4, 20, "one\r\ntwo\r\nthree");
        let forwards = copied(&mut p, pos(0, 1), pos(2, 2));
        let backwards = copied(&mut p, pos(2, 2), pos(0, 1));
        assert_eq!(forwards, backwards);
    }

    #[test]
    fn a_selection_reaches_into_the_scrollback() {
        // Five rows of screen and twelve lines: the first seven are history.
        let text: String = (0..12).map(|n| format!("line{n:02}")).collect::<Vec<_>>().join("\r\n");
        let mut p = screen(5, 20, &text);
        assert_eq!(history_len(p.screen_mut()), 7);
        assert_eq!(last_line(p.screen_mut()), 11);
        assert_eq!(copied(&mut p, pos(2, 0), pos(9, 5)), "line02\nline03\nline04\nline05\nline06\nline07\nline08\nline09");
        // And the screen's own scrollback is where it was.
        assert_eq!(p.screen().scrollback(), 0);
        p.screen_mut().set_scrollback(3);
        assert_eq!(copied(&mut p, pos(0, 0), pos(0, 5)), "line00");
        assert_eq!(p.screen().scrollback(), 3);
    }

    #[test]
    fn an_empty_selection_copies_nothing() {
        let mut p = screen(4, 20, "text");
        let s = Selection::press(p.screen_mut(), pos(0, 2), 1);
        assert!(s.span().is_none());
        assert_eq!(s.text(p.screen_mut()), None);
        let mut blank = Selection::press(p.screen_mut(), pos(2, 3), 1);
        assert!(blank.drag(p.screen_mut(), pos(2, 9)));
        assert_eq!(blank.text(p.screen_mut()), None, "only blanks");
    }

    #[test]
    fn a_double_press_selects_the_word_and_a_path_is_one() {
        let mut p = screen(4, 40, "cd /usr/local/bin now (ok)");
        let s = Selection::press(p.screen_mut(), pos(0, 8), 2);
        assert_eq!(s.text(p.screen_mut()).as_deref(), Some("/usr/local/bin"));
        let s = Selection::press(p.screen_mut(), pos(0, 0), 2);
        assert_eq!(s.text(p.screen_mut()).as_deref(), Some("cd"));
        // A bracket stands alone, and the word beside it is without it.
        let s = Selection::press(p.screen_mut(), pos(0, 23), 2);
        assert_eq!(s.text(p.screen_mut()).as_deref(), Some("ok"));
    }

    #[test]
    fn a_triple_press_selects_the_whole_line_wrapped_rows_included() {
        let mut p = screen(5, 10, "abcdefghijklmnopqrstuvwxy\r\nnext");
        let s = Selection::press(p.screen_mut(), pos(1, 4), 3);
        assert_eq!(s.text(p.screen_mut()).as_deref(), Some("abcdefghijklmnopqrstuvwxy"));
        let s = Selection::press(p.screen_mut(), pos(3, 1), 3);
        assert_eq!(s.text(p.screen_mut()).as_deref(), Some("next"));
    }

    #[test]
    fn a_drag_after_a_double_press_goes_by_words() {
        let mut p = screen(4, 40, "alpha beta gamma delta");
        let mut s = Selection::press(p.screen_mut(), pos(0, 7), 2);
        assert!(s.drag(p.screen_mut(), pos(0, 13)));
        assert_eq!(s.text(p.screen_mut()).as_deref(), Some("beta gamma"));
        assert!(s.drag(p.screen_mut(), pos(0, 1)));
        assert_eq!(s.text(p.screen_mut()).as_deref(), Some("alpha beta"));
    }

    #[test]
    fn a_press_alone_selects_nothing_and_a_drag_selects_from_the_cell_pressed() {
        let mut p = screen(4, 20, "hello world");
        let mut s = Selection::press(p.screen_mut(), pos(0, 6), 1);
        assert!(!s.drag(p.screen_mut(), pos(0, 6)), "the pointer is still on the cell");
        assert!(!s.release(), "a press without a drag selects nothing");
        let mut s = Selection::press(p.screen_mut(), pos(0, 6), 1);
        assert!(s.drag(p.screen_mut(), pos(0, 8)));
        assert!(s.release());
        assert_eq!(s.text(p.screen_mut()).as_deref(), Some("wor"));
        assert!(s.drag(p.screen_mut(), pos(0, 2)), "and a drag back past the start");
        assert_eq!(s.text(p.screen_mut()).as_deref(), Some("llo w"));
    }

    #[test]
    fn it_holds_while_scrolling_and_goes_when_its_lines_change() {
        let text: String = (0..12).map(|n| format!("line{n:02}")).collect::<Vec<_>>().join("\r\n");
        let mut p = screen(5, 20, &text);
        let mut s = Selection::press(p.screen_mut(), pos(2, 0), 1);
        s.drag(p.screen_mut(), pos(3, 5));
        assert!(s.holds(p.screen_mut()));
        p.screen_mut().set_scrollback(4);
        assert!(s.holds(p.screen_mut()), "scrolled back, the same lines");
        assert_eq!(s.text(p.screen_mut()).as_deref(), Some("line02\nline03"));
        p.screen_mut().set_scrollback(0);
        // More output pushes the lines up into the history, unchanged.
        p.process(b"\r\nmore");
        assert!(s.holds(p.screen_mut()));
        // Clearing the screen and drawing over them does not.
        p.process(b"\x1b[2J\x1b[Hnew");
        let mut q = screen(5, 20, &text);
        let mut t = Selection::press(q.screen_mut(), pos(9, 0), 1);
        t.drag(q.screen_mut(), pos(10, 5));
        q.process(b"\x1b[2J\x1b[Hnew");
        assert!(!t.holds(q.screen_mut()));
        // And a resize does.
        let mut r = screen(5, 20, &text);
        let mut u = Selection::press(r.screen_mut(), pos(2, 0), 1);
        u.drag(r.screen_mut(), pos(3, 5));
        r.screen_mut().set_size(5, 30);
        assert!(!u.holds(r.screen_mut()));
    }

    #[test]
    fn select_all_takes_the_history_and_the_screen_to_the_last_line_with_text() {
        let text: String = (0..12).map(|n| format!("line{n:02}")).collect::<Vec<_>>().join("\r\n");
        let mut p = screen(8, 20, &text);
        let all = Selection::all(p.screen_mut()).unwrap();
        let said = all.text(p.screen_mut()).unwrap();
        assert!(said.starts_with("line00\nline01\n") && said.ends_with("line11"), "{said:?}");
        assert_eq!(said.lines().count(), 12);
        assert!(Selection::all(screen(3, 10, "").screen_mut()).is_none());
    }

    #[test]
    fn the_highlight_is_the_rows_in_view_that_the_selection_touches() {
        let span = Span { start: pos(2, 3), end: pos(4, 1) };
        // The screen shows lines 1 to 5 of 20 columns.
        assert_eq!(highlight(span, 1, 5, 20), vec![(1, 3, 17), (2, 0, 20), (3, 0, 2)]);
        // Scrolled so only its last line is in view.
        assert_eq!(highlight(span, 4, 5, 20), vec![(0, 0, 2)]);
        assert!(highlight(span, 10, 5, 20).is_empty());
        let one = Span { start: pos(2, 4), end: pos(2, 9) };
        assert_eq!(highlight(one, 2, 3, 20), vec![(0, 4, 6)]);
    }

    #[test]
    fn presses_in_a_row_on_one_cell_count_up_to_three_and_then_start_again() {
        let t0 = std::time::Instant::now();
        let ms = |n| t0 + std::time::Duration::from_millis(n);
        let at = |n, c| LastPress { at: ms(n), pane: 0, row: 3, col: 5, clicks: c };
        assert_eq!(clicks(None, ms(0), 0, 3, 5), 1);
        assert_eq!(clicks(Some(at(0, 1)), ms(200), 0, 3, 5), 2);
        assert_eq!(clicks(Some(at(200, 2)), ms(350), 0, 3, 6), 3);
        assert_eq!(clicks(Some(at(350, 3)), ms(500), 0, 3, 6), 1);
        assert_eq!(clicks(Some(at(0, 1)), ms(900), 0, 3, 5), 1, "too late");
        assert_eq!(clicks(Some(at(0, 1)), ms(100), 1, 3, 5), 1, "another pane");
        assert_eq!(clicks(Some(at(0, 1)), ms(100), 0, 4, 5), 1, "another row");
    }
}
