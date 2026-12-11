//! The grey suggestion (#1661, slice 2): when the shell's line may be completed in grey, what that
//! grey is, and the keys that take it.
//!
//! The view draws it over the grid; it is never written into the grid, the scrollback, a
//! selection or a copy, and `describe` never reads it. Everything here reads only what `learn.rs`
//! already holds (`Tab::suggestion`, `Tab::typed`) and the screen as it is *now*: no suggester, no
//! file system and no listing is called from the draw or the key path.
//!
//! A ghost is shown, and a key takes it, only when all of these hold at that moment:
//! - the person's own tab, in a window that is not drawn for a Mind, with "Suggestions" on, and
//!   "Type in all panes" off (a key typed there goes to every pane, the ghost belongs to one);
//! - the shell is at its own marked prompt (`Phase::Typing`), not at a password prompt, not on the
//!   alternate screen, showing its live screen, with the cursor visible at the end of the line;
//! - the text on the line is exactly the text the suggestion was made for (`Tab::typed`), so a
//!   line that just changed shows no ghost, not even for a frame;
//! - the person has not pressed Esc on this line.

use unicode_width::UnicodeWidthChar;

use crate::model::{Model, Tab};
use crate::shell_marks::Phase;

/// The grey text, and where it starts.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Ghost {
    /// What follows the cursor, with every control, bidirectional and zero-width character gone:
    /// what is drawn is what a key inserts.
    pub text: String,
    pub row: u16,
    pub col: u16,
    /// How many cells of the row are left from the cursor to the pane's edge: the draw is
    /// clipped there, and the text never wraps onto the next row.
    pub room: u16,
}

/// What a key takes from the ghost.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Take {
    /// All of it: → and End.
    All,
    /// Up to the end of the next word: Ctrl+→.
    Word,
}

/// A suggestion's text made safe to draw and to insert: no control byte (C0, DEL, C1), no
/// bidirectional control and no zero-width or invisible character, so a kept entry can neither
/// repaint the screen, hide what will run, nor carry a newline into the pty.
pub fn clean(text: &str) -> String {
    text.chars().filter(|c| !c.is_control() && !hidden(*c)).collect()
}

fn hidden(c: char) -> bool {
    matches!(c,
        '\u{00ad}' | '\u{034f}' | '\u{061c}' | '\u{115f}' | '\u{1160}' | '\u{17b4}' | '\u{17b5}'
        | '\u{180b}'..='\u{180f}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}'
        | '\u{2060}'..='\u{206f}' | '\u{3164}' | '\u{fe00}'..='\u{fe0f}' | '\u{feff}' | '\u{ffa0}'
        | '\u{fff9}'..='\u{fffb}' | '\u{e0000}'..='\u{e0fff}')
}

/// The ghost for `tab` as the screen is now, or `None`.
pub fn shown(m: &Model, tab: &Tab) -> Option<Ghost> {
    if m.for_mind || !m.suggestions || tab.owner.is_some() || !tab.session.alive() {
        return None;
    }
    // Typing goes to every pane of a broadcasting tab; a grey line belongs to one.
    if m.group(tab.group).is_some_and(|g| g.broadcast) {
        return None;
    }
    let held = tab.suggestion.as_ref()?;
    let typed = tab.typed.as_deref()?;
    if tab.hidden.as_deref() == Some(typed) {
        return None;
    }
    // What is drawn is what a key inserts, so a suggestion `clean` would change (a name with a
    // bidirectional or zero-width character in it would name another file once cleaned), or that
    // holds a blank other than a plain space (a no-break space or a wide blank hides what follows),
    // is never offered.
    let text = clean(&held.ghost);
    if text != held.ghost || text.trim().is_empty() || text.chars().any(|c| (c.is_whitespace() && c != ' ') || c == '\u{2800}') {
        return None;
    }
    // The line it would make: no `\` that carries the line on, nothing a secret would be named in.
    let line = format!("{typed}{text}");
    if line.ends_with('\\') || crate::secrets::names_a_secret(&line) {
        return None;
    }
    tab.session.marks(|marks, screen| {
        if marks.phase() != Phase::Typing
            || marks.hidden()
            || screen.alternate_screen()
            || screen.hide_cursor()
            || screen.scrollback() != 0
        {
            return None;
        }
        // The line as it is on the screen right now is the line the suggestion was made for.
        if marks.typed(screen).as_deref() != Some(typed) {
            return None;
        }
        let (row, col) = screen.cursor_position();
        let (_, cols) = screen.size();
        // The cursor is at the end of the line: nothing after it on the row, and the row does
        // not go on into the next.
        if screen.row_wrapped(row) || (col..cols).any(|c| screen.cell(row, c).is_some_and(|cell| cell.has_contents())) {
            return None;
        }
        // Nothing that does not fit the row is shown, and nothing is shown partly: a take inserts
        // what is drawn, all of it.
        let room = cols.saturating_sub(col);
        (cells(&text) <= room).then_some(Ghost { text, row, col, room })
    })
}

/// What a key takes of `ghost`: the text to insert into the line.
pub fn taken(ghost: &Ghost, how: Take) -> String {
    match how {
        Take::All => ghost.text.clone(),
        Take::Word => {
            let rest = ghost.text.trim_start();
            let lead = ghost.text.len() - rest.len();
            let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
            ghost.text[..lead + end].to_string()
        }
    }
}

/// The cells `text` covers.
pub fn cells(text: &str) -> u16 {
    text.chars().map(|c| c.width().unwrap_or(0)).sum::<usize>().min(usize::from(u16::MAX)) as u16
}

/// The foot names the key for this many of the person's first grey suggestions (counted when one
/// appears after none, kept in the settings), and no more once they have taken one.
pub const HINTS: u8 = 4;

/// Whether the foot still names the key.
pub fn hinting(m: &Model) -> bool {
    m.hinted <= HINTS
}

/// What the window was last told, and now: the grey suggestion of each pane of the tab in front.
/// A change is drawn (`PART_SCREEN`); a quiet shell is not. Reads only held state and the screen.
/// A suggestion that newly appears counts toward the hints, and is kept in the settings.
pub fn refresh(m: &mut Model, fx: &mut crate::update::Fx) {
    let now: Vec<(u64, Option<Ghost>)> =
        m.active_group().map_or_else(Vec::new, |g| m.panes_of(g).map(|t| (t.id, shown(m, t))).collect());
    if now == m.ghosted {
        return;
    }
    let appeared = now.iter().any(|(_, g)| g.is_some()) && !m.ghosted.iter().any(|(_, g)| g.is_some());
    m.ghosted = now;
    fx.changed(crate::model::PART_SCREEN);
    if appeared && m.hinted <= HINTS {
        m.hinted += 1;
        crate::update::panes::keep(m, fx);
    }
}

/// A key took some of the ghost: type it into the line, as the person's own text. It is checked
/// again against the screen as it is, and a ghost no longer shown takes nothing. Never a newline
/// or a control byte (`clean`), bracketed where the shell has asked for it (`Session::paste`),
/// and it runs nothing: the person presses Enter.
pub fn take(m: &mut Model, fx: &mut crate::update::Fx, how: Take) {
    let Some(tab) = m.tab() else { return };
    let Some(text) = shown(m, tab).map(|g| taken(&g, how)).filter(|t| !t.is_empty()) else { return };
    let session = tab.session.clone();
    session.set_scrollback(0);
    if let Err(e) = session.paste(&text) {
        crate::update::say(m, fx, e);
    }
    crate::update::frame::mark_due(m, fx);
    // They know the key now.
    m.hinted = HINTS + 1;
    crate::update::panes::keep(m, fx);
    refresh(m, fx);
}

/// Esc: no grey on this line until it changes.
pub fn hide(m: &mut Model, fx: &mut crate::update::Fx) {
    if let Some(tab) = m.tabs.get_mut(m.active) {
        tab.hidden = tab.typed.clone();
    }
    refresh(m, fx);
}

/// The switch in the More menu.
pub fn switch(m: &mut Model, fx: &mut crate::update::Fx) {
    m.suggestions = !m.suggestions;
    crate::update::panes::keep(m, fx);
    refresh(m, fx);
}

/// What the foot says while a ghost is shown and the person has not yet learned the keys.
pub const HINT: &str = "\u{2192} takes the grey suggestion \u{b7} Esc hides it";

#[cfg(test)]
#[path = "ghost_tests.rs"]
mod tests;
