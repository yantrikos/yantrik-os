//! The keyboard into the bubble's own input (#1481): a Wayland key (smithay's keysym and the
//! utf8 text xkb made of it) becomes the Slint key events the real `TextInput` edits itself from.
//! Nothing here builds the question: arrows, Home/End, Backspace/Delete, selection, word moves and
//! undo are the input's own.
//!
//! Slint reads its modifiers from the modifier keys' own presses, so those are forwarded too.
//! Ctrl and Alt change what xkb says a key is (Ctrl+A is `\u{1}`), so with either held the key is
//! named by its keysym. There is no clipboard (the locator client is offered no data-device
//! global, #1460), so Ctrl+V reaches an input that has nothing to paste and does nothing.

use slint::platform::{Key, WindowEvent};
use slint::SharedString;
use smithay_client_toolkit::seat::keyboard::Keysym;

/// The modifiers held, as the compositor last said.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mods {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
}

/// What the key is doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Press,
    Repeat,
    Release,
}

fn key(k: Key) -> SharedString {
    k.into()
}

/// The text Slint knows a key by, or `None` for a key the input has no use for.
pub fn text_for(keysym: Keysym, utf8: Option<&str>, mods: Mods) -> Option<SharedString> {
    let named = match keysym {
        Keysym::Left | Keysym::KP_Left => Key::LeftArrow,
        Keysym::Right | Keysym::KP_Right => Key::RightArrow,
        Keysym::Up | Keysym::KP_Up => Key::UpArrow,
        Keysym::Down | Keysym::KP_Down => Key::DownArrow,
        Keysym::Home | Keysym::KP_Home => Key::Home,
        Keysym::End | Keysym::KP_End => Key::End,
        Keysym::Page_Up | Keysym::KP_Page_Up => Key::PageUp,
        Keysym::Page_Down | Keysym::KP_Page_Down => Key::PageDown,
        Keysym::BackSpace => Key::Backspace,
        Keysym::Delete | Keysym::KP_Delete => Key::Delete,
        Keysym::Insert | Keysym::KP_Insert => Key::Insert,
        Keysym::Return | Keysym::KP_Enter => Key::Return,
        Keysym::Tab => Key::Tab,
        Keysym::ISO_Left_Tab => Key::Backtab,
        Keysym::Escape => Key::Escape,
        Keysym::Shift_L => Key::Shift,
        Keysym::Shift_R => Key::ShiftR,
        Keysym::Control_L => Key::Control,
        Keysym::Control_R => Key::ControlR,
        Keysym::Alt_L => Key::Alt,
        Keysym::Alt_R | Keysym::ISO_Level3_Shift => Key::AltGr,
        Keysym::Meta_L | Keysym::Super_L => Key::Meta,
        Keysym::Meta_R | Keysym::Super_R => Key::MetaR,
        _ => {
            // Ctrl+A is the letter, not the control code xkb makes of it.
            if mods.ctrl || mods.alt {
                let c = keysym.key_char()?;
                if c.is_control() {
                    return None;
                }
                return Some(c.to_lowercase().collect::<String>().into());
            }
            let text = utf8?;
            if text.is_empty() || text.chars().any(char::is_control) {
                return None;
            }
            return Some(text.into());
        }
    };
    Some(key(named))
}

/// Whether this key would put text into the input (a letter, a space, a Shift+Enter line break),
/// as opposed to editing, moving, Enter, or a Ctrl shortcut. Alt does not stop it: Slint's input
/// refuses only with Control held, so Alt+letter still types the letter.
pub fn inserts_text(keysym: Keysym, utf8: Option<&str>, mods: Mods) -> bool {
    if mods.ctrl {
        return false;
    }
    // Shift+Enter breaks the line in the composer, which is text.
    if mods.shift && matches!(keysym, Keysym::Return | Keysym::KP_Enter) {
        return true;
    }
    text_for(keysym, utf8, mods)
        // Slint names its special keys with control or private-use characters (Return is
        // "\n", Backspace "\u{8}", the arrows U+F700..).
        .is_some_and(|t| {
            !t.chars()
                .any(|c| c.is_control() || ('\u{f700}'..='\u{f8ff}').contains(&c))
        })
}

/// Whether a key is dropped because it would carry the draft past `most` characters: only a press
/// or repeat that would insert text. Editing, navigation and Enter always pass.
pub fn dropped_at_cap(
    phase: Phase,
    keysym: Keysym,
    utf8: Option<&str>,
    mods: Mods,
    typed: usize,
    most: usize,
) -> bool {
    // The key's own length counts, so one compose result cannot carry the draft past `most`.
    phase != Phase::Release
        && inserts_text(keysym, utf8, mods)
        && typed + text_for(keysym, utf8, mods).map_or(1, |t| t.chars().count()) > most
}

/// The Slint events for one key. Alt+Left and Alt+Right move by a word, as Ctrl does: Slint's
/// word modifier here is Control, so the move is sent with Control held for its length.
pub fn events(phase: Phase, keysym: Keysym, utf8: Option<&str>, mods: Mods) -> Vec<WindowEvent> {
    let Some(text) = text_for(keysym, utf8, mods) else {
        return Vec::new();
    };
    let one = |text: SharedString| match phase {
        Phase::Press => WindowEvent::KeyPressed { text },
        Phase::Repeat => WindowEvent::KeyPressRepeated { text },
        Phase::Release => WindowEvent::KeyReleased { text },
    };
    let alt_word = mods.alt
        && !mods.ctrl
        && matches!(
            keysym,
            Keysym::Left | Keysym::Right | Keysym::KP_Left | Keysym::KP_Right
        );
    if alt_word {
        return vec![
            WindowEvent::KeyPressed {
                text: key(Key::Control),
            },
            one(text),
            WindowEvent::KeyReleased {
                text: key(Key::Control),
            },
        ];
    }
    vec![one(text)]
}

/// Every modifier let go: a bubble that opens while Shift is held must not start shifted.
pub fn release_modifiers() -> Vec<WindowEvent> {
    [
        Key::Shift,
        Key::ShiftR,
        Key::Control,
        Key::ControlR,
        Key::Alt,
        Key::AltGr,
        Key::Meta,
        Key::MetaR,
    ]
    .into_iter()
    .map(|k| WindowEvent::KeyReleased { text: key(k) })
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: Mods = Mods {
        ctrl: false,
        alt: false,
        shift: false,
    };

    fn text(k: Keysym, u: Option<&str>, m: Mods) -> Option<String> {
        text_for(k, u, m).map(|t| t.to_string())
    }

    #[test]
    fn the_cap_holds_with_alt_shift_enter_and_long_text() {
        let alt = Mods { alt: true, ..NONE };
        let shift = Mods {
            shift: true,
            ..NONE
        };
        let ctrl = Mods { ctrl: true, ..NONE };
        let at = |sym, u, m, typed| dropped_at_cap(Phase::Press, sym, u, m, typed, 300);
        assert!(
            at(Keysym::q, Some("q"), alt, 300),
            "Alt+letter types the letter"
        );
        assert!(dropped_at_cap(
            Phase::Repeat,
            Keysym::q,
            Some("q"),
            alt,
            300,
            300
        ));
        assert!(
            at(Keysym::Return, Some("\r"), shift, 300),
            "Shift+Enter breaks the line"
        );
        assert!(!at(Keysym::Return, Some("\r"), NONE, 300), "Enter sends");
        assert!(
            at(Keysym::a, Some("abcdefgh"), NONE, 299),
            "one compose result past the cap"
        );
        assert!(
            !at(Keysym::a, Some("a"), NONE, 299),
            "the last character fits"
        );
        assert!(
            !at(Keysym::BackSpace, Some("\u{8}"), NONE, 300),
            "editing passes"
        );
        assert!(
            !at(Keysym::Left, None, alt, 300),
            "Alt+Left moves by a word"
        );
        assert!(!at(Keysym::a, Some("a"), ctrl, 300), "Ctrl+A selects");
        assert!(!dropped_at_cap(
            Phase::Release,
            Keysym::q,
            Some("q"),
            alt,
            300,
            300
        ));
    }

    #[test]
    fn typed_text_goes_through_as_it_is() {
        assert_eq!(text(Keysym::a, Some("a"), NONE).as_deref(), Some("a"));
        assert_eq!(text(Keysym::eacute, Some("é"), NONE).as_deref(), Some("é"));
        assert_eq!(text(Keysym::space, Some(" "), NONE).as_deref(), Some(" "));
    }

    #[test]
    fn the_editing_keys_are_slints_own() {
        for (sym, key) in [
            (Keysym::Left, Key::LeftArrow),
            (Keysym::Right, Key::RightArrow),
            (Keysym::Up, Key::UpArrow),
            (Keysym::Down, Key::DownArrow),
            (Keysym::Home, Key::Home),
            (Keysym::End, Key::End),
            (Keysym::BackSpace, Key::Backspace),
            (Keysym::Delete, Key::Delete),
            (Keysym::Return, Key::Return),
            (Keysym::KP_Enter, Key::Return),
            (Keysym::Tab, Key::Tab),
            (Keysym::ISO_Left_Tab, Key::Backtab),
            (Keysym::Escape, Key::Escape),
            (Keysym::Shift_L, Key::Shift),
            (Keysym::Control_L, Key::Control),
            (Keysym::Alt_L, Key::Alt),
        ] {
            assert_eq!(text_for(sym, Some("\u{1}"), NONE), Some(key.into()));
        }
    }

    #[test]
    fn ctrl_a_is_the_letter_not_the_control_code() {
        let ctrl = Mods { ctrl: true, ..NONE };
        assert_eq!(text(Keysym::a, Some("\u{1}"), ctrl).as_deref(), Some("a"));
        // Shift held: still the lower-case letter, with Shift's own press for the redo.
        let both = Mods {
            ctrl: true,
            shift: true,
            alt: false,
        };
        assert_eq!(text(Keysym::A, Some("\u{1a}"), both).as_deref(), Some("a"));
    }

    #[test]
    fn a_control_code_alone_is_not_text() {
        assert_eq!(text(Keysym::NoSymbol, Some("\u{1b}"), NONE), None);
        assert_eq!(text(Keysym::F5, None, NONE), None);
        assert_eq!(text(Keysym::F5, Some(""), NONE), None);
    }

    #[test]
    fn a_repeat_and_a_release_are_their_own_events() {
        let r = events(Phase::Repeat, Keysym::Left, None, NONE);
        assert!(matches!(r[..], [WindowEvent::KeyPressRepeated { .. }]));
        let u = events(Phase::Release, Keysym::Left, None, NONE);
        assert!(matches!(u[..], [WindowEvent::KeyReleased { .. }]));
    }

    #[test]
    fn alt_arrows_move_by_a_word_with_control_held_for_the_move() {
        let alt = Mods { alt: true, ..NONE };
        let ev = events(Phase::Press, Keysym::Left, None, alt);
        assert_eq!(ev.len(), 3);
        assert!(matches!(&ev[0], WindowEvent::KeyPressed { text } if *text == key(Key::Control)));
        assert!(matches!(&ev[1], WindowEvent::KeyPressed { text } if *text == key(Key::LeftArrow)));
        assert!(matches!(&ev[2], WindowEvent::KeyReleased { text } if *text == key(Key::Control)));
        // Ctrl itself needs nothing added.
        let ctrl = Mods { ctrl: true, ..NONE };
        assert_eq!(events(Phase::Press, Keysym::Left, None, ctrl).len(), 1);
    }

    #[test]
    fn no_modifier_is_left_held() {
        assert_eq!(release_modifiers().len(), 8);
    }
}
