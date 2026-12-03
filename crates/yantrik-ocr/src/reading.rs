//! One look at a display: what it says, and how much of that had to be read.

use std::time::Instant;

use crate::memory::Memory;
use crate::read::{Bounds, Found, Line, Reader, Timing};

/// What one look found, and what it cost.
#[derive(Debug, Clone, PartialEq)]
pub struct Reading {
    pub width: u32,
    pub height: u32,
    pub lines: Vec<Line>,
    /// Rectangles read afresh on this look.
    pub read: usize,
    /// Rectangles that held exactly the pixels they held when last read, and were not read.
    pub remembered: usize,
    /// The whole image was the one last looked at: nothing was found or read again.
    pub unchanged: bool,
    pub timing: Timing,
    pub seconds: f64,
}

impl Reading {
    /// The reading as the shell hands it on. `lines` and `clipped` are the shape `read_screen`
    /// has always answered with; the rest says what the look cost.
    pub fn to_json(&self, max_lines: usize) -> serde_json::Value {
        let tenths = |seconds: f64| (seconds * 10.0).round() / 10.0;
        let millis = |seconds: f64| (seconds * 1000.0).round() as u64;
        serde_json::json!({
            "clipped": self.lines.len() > max_lines,
            "width": self.width,
            "height": self.height,
            "seconds": tenths(self.seconds),
            "lines": self.lines.iter().take(max_lines).map(|l| serde_json::json!({
                "text": l.text,
                "box": [l.x, l.y, l.w, l.h],
            })).collect::<Vec<_>>(),
            "cost": {
                "read": self.read,
                "remembered": self.remembered,
                "unchanged": self.unchanged,
                "find_ms": millis(self.timing.find),
                "read_ms": millis(self.timing.read),
                "total_ms": millis(self.seconds),
            },
        })
    }
}

/// Look at an RGB image of the display `space`, reading only what `memory` does not already
/// hold for exactly these pixels. With `remember` false the look neither uses nor adds to the
/// memory: for a caller that has no name of its own, whose reads must not be made faster or
/// slower by anyone else's.
pub fn look(reader: &Reader, memory: &mut Memory, space: &str, remember: bool, rgb: &[u8], width: u32, height: u32) -> Result<Reading, String> {
    look_with(memory, space, remember, rgb, width, height, |wanted| reader.find_and_read(rgb, width, height, wanted))
}

/// What a finder is handed: the function that says which of the lines it found are to be read.
type Wanted<'a> = &'a mut dyn FnMut(&[Bounds]) -> Vec<bool>;

/// [`look`], with the finding and reading given: `find` is handed the function that says which
/// of the lines found are to be read.
fn look_with(
    memory: &mut Memory,
    space: &str,
    remember: bool,
    rgb: &[u8],
    width: u32,
    height: u32,
    find: impl FnOnce(Wanted) -> Result<Found, String>,
) -> Result<Reading, String> {
    let started = Instant::now();
    let image = memory.image_key(rgb, width, height);
    if let Some(lines) = remember.then(|| memory.same_image(space, image)).flatten() {
        return Ok(Reading { width, height, lines, read: 0, remembered: 0, unchanged: true, timing: Timing::default(), seconds: started.elapsed().as_secs_f64() });
    }

    let mut keys = Vec::new();
    let mut recalled = Vec::new();
    let found = find(&mut |bounds| {
        bounds
            .iter()
            .map(|bounds| {
                let key = memory.line_key(rgb, width, bounds);
                let said = if remember { memory.recall(space, key, bounds) } else { None };
                let unread = said.is_none();
                keys.push(key);
                recalled.push(said);
                unread
            })
            .collect()
    })?;

    let (mut read, mut remembered) = (0, 0);
    let mut lines = Vec::new();
    for (((bounds, fresh), key), said) in found.bounds.iter().zip(found.lines).zip(keys).zip(recalled) {
        let line = match said {
            Some(line) => {
                remembered += 1;
                line
            }
            None => {
                read += 1;
                if remember {
                    memory.keep(space, key, bounds, fresh.as_ref());
                }
                fresh
            }
        };
        lines.extend(line);
    }
    if remember {
        memory.keep_image(space, image, &lines);
    }
    Ok(Reading { width, height, lines, read, remembered, unchanged: false, timing: found.timing, seconds: started.elapsed().as_secs_f64() })
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: u32 = 32;
    const H: u32 = 16;

    /// A picture with one patch of "ink", and a finder that finds that patch and reads it as
    /// `text`, counting the rectangles it was asked to read.
    fn picture(ink: u8) -> Vec<u8> {
        let mut rgb = vec![20u8; (W * H * 3) as usize];
        rgb[(4 * W as usize + 4) * 3] = ink;
        rgb
    }

    fn finds<'a>(text: &'a str, asked: &'a std::cell::Cell<usize>) -> impl FnOnce(Wanted) -> Result<Found, String> + 'a {
        move |wanted| {
            let bounds = vec![Bounds { x: 2, y: 2, w: 20, h: 8 }];
            let read = wanted(&bounds);
            asked.set(asked.get() + read.iter().filter(|r| **r).count());
            let lines = read.iter().map(|r| r.then(|| Line { text: text.into(), x: 3, y: 3, w: 10, h: 4 })).collect();
            Ok(Found { bounds, lines, timing: Timing::default() })
        }
    }

    #[test]
    fn a_look_that_remembers_is_answered_from_what_it_remembered() {
        let (mut memory, rgb, asked) = (Memory::default(), picture(200), std::cell::Cell::new(0));
        let first = look_with(&mut memory, "s", true, &rgb, W, H, finds("one", &asked)).unwrap();
        assert_eq!((first.read, first.remembered), (1, 0));
        let again = look_with(&mut memory, "s", true, &rgb, W, H, |_| Err("the same image is not looked at again".into())).unwrap();
        assert!(again.unchanged, "the whole image was the last one looked at");
        assert_eq!(again.lines, first.lines);
    }

    /// A caller with no name of its own: its looks leave nothing behind and take nothing from
    /// what anyone else left, so what it learns from the time a look took is nothing.
    #[test]
    fn a_look_that_does_not_remember_leaves_nothing_and_takes_nothing() {
        let (mut memory, rgb, asked) = (Memory::default(), picture(200), std::cell::Cell::new(0));
        // Somebody else, with a name, read this very picture.
        look_with(&mut memory, "mind_view/mind:A", true, &rgb, W, H, finds("secret", &asked)).unwrap();
        let before = asked.get();
        // The same space, the same picture, from a caller that remembers nothing.
        let mine = look_with(&mut memory, "mind_view/mind:A", false, &rgb, W, H, finds("mine", &asked)).unwrap();
        assert_eq!((mine.read, mine.remembered, mine.unchanged), (1, 0, false), "read afresh, not answered from memory");
        assert_eq!(mine.lines[0].text, "mine");
        assert_eq!(asked.get(), before + 1);
        // And it left nothing: a fresh space has nothing, and a look that does not remember
        // does not fill one.
        let other = picture(90);
        look_with(&mut memory, "mind_view/unnamed", false, &other, W, H, finds("x", &asked)).unwrap();
        let key = memory.image_key(&other, W, H);
        assert_eq!(memory.same_image("mind_view/unnamed", key), None, "the image was not kept");
        let line = memory.line_key(&other, W, &Bounds { x: 2, y: 2, w: 20, h: 8 });
        assert_eq!(memory.recall("mind_view/unnamed", line, &Bounds { x: 2, y: 2, w: 20, h: 8 }), None, "the line was not kept");
    }

    fn reading(lines: usize) -> Reading {
        let line = |n: usize| Line { text: format!("line {n}"), x: 4, y: 20 * n as i32, w: 100, h: 16 };
        Reading { width: 1280, height: 800, lines: (0..lines).map(line).collect(), read: 2, remembered: lines.saturating_sub(2), unchanged: false, timing: Timing { find: 0.4012, read: 0.0304 }, seconds: 0.4321 }
    }

    #[test]
    fn a_reading_keeps_the_shape_the_shell_has_always_been_given() {
        let json = reading(3).to_json(300);
        assert_eq!(json["width"], 1280);
        assert_eq!(json["height"], 800);
        assert_eq!(json["seconds"], 0.4);
        assert_eq!(json["clipped"], false);
        assert_eq!(json["lines"][1], serde_json::json!({ "text": "line 1", "box": [4, 20, 100, 16] }));
    }

    #[test]
    fn a_reading_says_what_it_cost() {
        let json = reading(40).to_json(300);
        assert_eq!(json["cost"], serde_json::json!({ "read": 2, "remembered": 38, "unchanged": false, "find_ms": 401, "read_ms": 30, "total_ms": 432 }));
    }

    #[test]
    fn more_lines_than_asked_for_are_cut_and_said_to_be() {
        let json = reading(10).to_json(4);
        assert_eq!(json["lines"].as_array().map(Vec::len), Some(4));
        assert_eq!(json["clipped"], true);
    }
}
