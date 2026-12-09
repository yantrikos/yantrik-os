//! A line settles onto its own ink, whatever rectangle the finder gave it.

use super::*;
use crate::memory::Memory;

const WIDTH: u32 = 200;
const HEIGHT: u32 = 120;
const PAPER: [u8; 3] = [29, 31, 33];
const PEN: [u8; 3] = [216, 222, 233];

fn paper() -> Vec<u8> {
    PAPER.iter().copied().cycle().take((WIDTH * HEIGHT * 3) as usize).collect()
}

fn fill(rgb: &mut [u8], x: u32, y: u32, w: u32, h: u32, colour: [u8; 3]) {
    for row in y..y + h {
        for column in x..x + w {
            let at = ((row * WIDTH + column) * 3) as usize;
            rgb[at..at + 3].copy_from_slice(&colour);
        }
    }
}

/// A line of `glyphs` letters, each 6 wide with 2 of air between, `tall` high, with its top
/// left at `x`, `y`. Every letter is a little different, so a line is not its own neighbour.
fn write(rgb: &mut [u8], x: u32, y: u32, glyphs: u32, tall: u32, seed: u8) {
    for n in 0..glyphs {
        fill(rgb, x + n * 8, y, 6, tall, PEN);
        // A notch that depends on the letter and the line.
        let notch = (n as u8).wrapping_mul(3).wrapping_add(seed) % 4;
        fill(rgb, x + n * 8 + 2, y + 2 + notch as u32, 2, 2, PAPER);
    }
}

/// The ink of a 20-letter line at `x`, `y`, 10 high: where it should settle, with its margin.
fn settled(x: u32, y: u32) -> Bounds {
    Bounds { x: x - 2, y: y - 2, w: 20 * 8 - 2 + 4, h: 10 + 4 }
}

#[test]
fn a_line_settles_to_the_same_rectangle_however_the_finder_wobbled() {
    let mut rgb = paper();
    write(&mut rgb, 10, 40, 20, 10, 1);
    for found in [
        Bounds { x: 7, y: 37, w: 164, h: 16 },
        Bounds { x: 8, y: 38, w: 166, h: 15 },
        Bounds { x: 6, y: 36, w: 163, h: 18 },
        // Cut into the letters at the top and the left, and short at the bottom.
        Bounds { x: 12, y: 42, w: 158, h: 7 },
        Bounds { x: 9, y: 35, w: 160, h: 12 },
    ] {
        assert_eq!(settle(&rgb, WIDTH, HEIGHT, &found), settled(10, 40), "from {found:?}");
    }
}

/// The reason for all of this: a terminal that scrolled. The line is the same pixels one row
/// of text higher, and the finder's rectangle around it is not the one it drew before.
#[test]
fn a_line_that_moved_settles_onto_the_same_pixels_and_is_remembered() {
    let (mut before, mut after) = (paper(), paper());
    for (n, seed) in [(0u32, 11u8), (1, 22), (2, 33)] {
        write(&mut before, 10, 30 + n * 17, 20, 10, seed);
        write(&mut after, 10, 13 + n * 17, 20, 10, seed);
    }
    let memory = Memory::default();
    let middle_before = settle(&before, WIDTH, HEIGHT, &Bounds { x: 8, y: 45, w: 163, h: 14 });
    let middle_after = settle(&after, WIDTH, HEIGHT, &Bounds { x: 7, y: 27, w: 166, h: 17 });
    assert_eq!(middle_before, settled(10, 47));
    assert_eq!(middle_after, settled(10, 30));
    assert_eq!(memory.line_key(&before, WIDTH, &middle_before), memory.line_key(&after, WIDTH, &middle_after), "the same pixels, one line higher");
    let other_line = settle(&after, WIDTH, HEIGHT, &Bounds { x: 8, y: 45, w: 163, h: 14 });
    assert_ne!(memory.line_key(&after, WIDTH, &other_line), memory.line_key(&after, WIDTH, &middle_after), "the line below is another line");
}

#[test]
fn the_dot_of_an_i_stays_with_its_line() {
    let mut rgb = paper();
    write(&mut rgb, 10, 44, 20, 6, 1);
    // A dot two rows tall, two blank rows above the letters.
    fill(&mut rgb, 30, 40, 2, 2, PEN);
    let found = Bounds { x: 8, y: 38, w: 163, h: 14 };
    let line = settle(&rgb, WIDTH, HEIGHT, &found);
    assert_eq!((line.y, line.y + line.h), (38, 52), "from two above the dot to two below the letters");
}

#[test]
fn the_tips_of_the_next_lines_letters_are_not_taken_for_a_speck() {
    let mut rgb = paper();
    write(&mut rgb, 10, 40, 20, 10, 1);
    // The next line starts three rows below, and the finder's rectangle reaches two rows into it.
    write(&mut rgb, 10, 53, 20, 10, 2);
    let found = Bounds { x: 8, y: 38, w: 163, h: 17 };
    let line = settle(&rgb, WIDTH, HEIGHT, &found);
    assert_eq!((line.y, line.y + line.h), (38, 52), "the line's own ten rows and the air around them");
}

#[test]
fn the_margin_is_only_ever_air() {
    let mut rgb = paper();
    write(&mut rgb, 10, 40, 20, 10, 1);
    // Another line one row below: there is one row of air under this one, not two.
    write(&mut rgb, 10, 51, 20, 10, 2);
    let line = settle(&rgb, WIDTH, HEIGHT, &Bounds { x: 8, y: 38, w: 163, h: 13 });
    assert_eq!(line.y + line.h, 51, "the margin stops at the next line's ink");
    assert_eq!(line.y, 38);
}

#[test]
fn text_over_a_picture_keeps_the_rectangle_the_finder_gave_it() {
    // No two neighbouring pixels alike: nothing here is paper, so the ink has no edge.
    let rgb: Vec<u8> = (0..WIDTH * HEIGHT * 3).map(|n| (n.wrapping_mul(2654435761) >> 13) as u8).collect();
    let found = Bounds { x: 20, y: 30, w: 100, h: 16 };
    assert_eq!(settle(&rgb, WIDTH, HEIGHT, &found), found);
}

#[test]
fn a_rectangle_with_nothing_in_it_is_left_alone() {
    let rgb = paper();
    let found = Bounds { x: 20, y: 30, w: 100, h: 16 };
    assert_eq!(settle(&rgb, WIDTH, HEIGHT, &found), found);
    let empty = Bounds { x: 20, y: 30, w: 0, h: 0 };
    assert_eq!(settle(&rgb, WIDTH, HEIGHT, &empty), empty);
    let outside = Bounds { x: WIDTH - 10, y: 30, w: 40, h: 16 };
    assert_eq!(settle(&rgb, WIDTH, HEIGHT, &outside), outside, "a rectangle that is not in the picture is not read from it");
}

#[test]
fn a_line_at_the_edge_of_the_picture_settles_without_reaching_outside() {
    let mut rgb = paper();
    write(&mut rgb, 0, 0, 20, 10, 1);
    let line = settle(&rgb, WIDTH, HEIGHT, &Bounds { x: 0, y: 0, w: 162, h: 13 });
    assert_eq!(line, Bounds { x: 0, y: 0, w: 20 * 8 - 2 + 2, h: 12 }, "air only on the sides that have any");
    let mut last = paper();
    write(&mut last, 10, HEIGHT - 10, 20, 10, 1);
    let line = settle(&last, WIDTH, HEIGHT, &Bounds { x: 8, y: HEIGHT - 13, w: 163, h: 13 });
    assert_eq!((line.y, line.y + line.h), (HEIGHT - 12, HEIGHT));
}

#[test]
fn a_line_that_runs_into_something_wider_keeps_the_found_rectangle() {
    let mut rgb = paper();
    // A rule right across the picture through the middle of the letters: the line has no left
    // or right edge of its own.
    write(&mut rgb, 30, 40, 10, 10, 1);
    fill(&mut rgb, 0, 44, WIDTH, 2, PEN);
    let found = Bounds { x: 28, y: 38, w: 82, h: 14 };
    assert_eq!(settle(&rgb, WIDTH, HEIGHT, &found), found);
}

/// The rows `line` covers, as a range.
fn rows_of(line: &Bounds) -> std::ops::Range<u32> {
    line.y..line.y + line.h
}

#[test]
fn an_underlined_line_keeps_its_letters() {
    for gap in [1, 2] {
        let mut rgb = paper();
        write(&mut rgb, 10, 40, 20, 10, 1);
        // The rule is as wide as the text and lies `gap` blank rows under it.
        fill(&mut rgb, 10, 50 + gap, 20 * 8 - 2, 1, PEN);
        let line = settle(&rgb, WIDTH, HEIGHT, &Bounds { x: 8, y: 38, w: 163, h: 17 });
        assert!(rows_of(&line).start <= 40 && rows_of(&line).end >= 51 + gap, "gap {gap}: letters and rule, got {line:?}");
        assert!(rows_of(&line).end <= 51 + gap + MARGIN, "gap {gap}: no more than the rule's own margin, got {line:?}");
    }
}

#[test]
fn a_field_border_inside_the_found_rectangle_is_not_the_line() {
    let mut rgb = paper();
    write(&mut rgb, 10, 40, 10, 10, 1);
    // The bottom border of a field: two rows thick, two rows under the text, much wider than it.
    fill(&mut rgb, 6, 52, 88, 2, PEN);
    let line = settle(&rgb, WIDTH, HEIGHT, &Bounds { x: 6, y: 38, w: 88, h: 18 });
    assert!(rows_of(&line).start <= 40 && rows_of(&line).end >= 54, "the letters, and the border they sit on, got {line:?}");
    assert!(line.h >= 14, "not the border alone, got {line:?}");
}

#[test]
fn two_rows_in_one_found_rectangle_keep_the_found_rectangle() {
    let mut rgb = paper();
    write(&mut rgb, 10, 38, 20, 10, 1);
    write(&mut rgb, 10, 52, 20, 10, 2);
    let found = Bounds { x: 8, y: 36, w: 163, h: 28 };
    assert_eq!(settle(&rgb, WIDTH, HEIGHT, &found), found, "the ink does not say which row is the line");
}

#[test]
fn the_dot_of_an_i_in_large_type_stays_with_its_line() {
    let mut rgb = paper();
    // A body 16 rows tall, and a dot 4 × 4 standing 3 blank rows above it.
    write(&mut rgb, 10, 46, 20, 16, 1);
    fill(&mut rgb, 30, 39, 4, 4, PEN);
    let found = Bounds { x: 8, y: 36, w: 163, h: 30 };
    let line = settle(&rgb, WIDTH, HEIGHT, &found);
    // From two rows above the dot (it starts at 39) to two below the body (it ends at 62):
    // settled onto the ink, not given back as found. A fixed three-row speck would call the
    // four-row dot another line, and fall back to `found`.
    assert_eq!(rows_of(&line), 37..64, "the dot is part of the line");
    assert_ne!(line, found);
}

/// Specks that are not wholly inside what the finder found are the neighbours', not the line's.
#[test]
fn a_speck_that_is_not_wholly_inside_the_found_rectangle_is_not_the_lines() {
    let mut rgb = paper();
    write(&mut rgb, 10, 40, 20, 10, 1);
    // Two rows of ink a row above the finder's rectangle, three above the letters.
    fill(&mut rgb, 30, 35, 6, 2, PEN);
    let found = Bounds { x: 8, y: 38, w: 163, h: 14 };
    assert_eq!(rows_of(&settle(&rgb, WIDTH, HEIGHT, &found)), 38..52, "not reaching up to the ink above");
    // And the same below: it starts inside the rectangle's air but ends past it.
    let mut rgb = paper();
    write(&mut rgb, 10, 40, 20, 10, 1);
    fill(&mut rgb, 30, 53, 6, 3, PEN);
    let found = Bounds { x: 8, y: 38, w: 163, h: 14 };
    assert_eq!(rows_of(&settle(&rgb, WIDTH, HEIGHT, &found)), 38..52, "not reaching down to the ink below");
}

/// Ink that goes on to the edge of where the line is looked for has no edge of its own.
#[test]
fn ink_that_runs_on_past_where_it_is_looked_for_keeps_the_found_rectangle() {
    let found = Bounds { x: 8, y: 38, w: 163, h: 14 };
    let mut above = paper();
    write(&mut above, 10, 30, 20, 20, 1);
    assert_eq!(settle(&above, WIDTH, HEIGHT, &found), found, "ink past the top");
    let mut below = paper();
    write(&mut below, 10, 40, 20, 30, 1);
    assert_eq!(settle(&below, WIDTH, HEIGHT, &found), found, "ink past the bottom");
}

#[test]
fn a_found_rectangle_taller_than_any_line_is_kept_without_looking() {
    let mut rgb: Vec<u8> = PAPER.iter().copied().cycle().take((WIDTH * 400 * 3) as usize).collect();
    write(&mut rgb, 10, 100, 20, 10, 1);
    let found = Bounds { x: 0, y: 0, w: WIDTH, h: 300 };
    assert_eq!(settle(&rgb, WIDTH, 400, &found), found);
}

/// Real type: DejaVu Sans, drawn with ImageMagick 6 (`settle_font.pgm`, 128 × 100, grey, binary
/// PGM). From the top: "Read the docs" at 15 px with a rule three rows under it, "École à
/// Genève" at 16 px, and "mini fix" at 30 px, whose dots stand 2 rows clear of the body.
fn font() -> (Vec<u8>, u32, u32) {
    let file = include_bytes!("settle_font.pgm");
    let mut fields = file.splitn(4, |byte| *byte == b'\n');
    let text = |field: Option<&[u8]>| String::from_utf8_lossy(field.unwrap_or_default()).into_owned();
    assert_eq!(text(fields.next()), "P5");
    let size = text(fields.next());
    let (w, h) = size.split_once(' ').unwrap();
    let _ = fields.next();
    let grey = fields.next().unwrap();
    let rgb = grey.iter().flat_map(|g| [*g; 3]).collect();
    (rgb, w.parse().unwrap(), h.parse().unwrap())
}

#[test]
fn real_type_with_a_rule_under_it_keeps_its_letters() {
    let (rgb, w, h) = font();
    // The text is rows 4 to 16 and the rule is row 20.
    let line = settle(&rgb, w, h, &Bounds { x: 2, y: 2, w: 104, h: 22 });
    assert!(rows_of(&line).start <= 4 && rows_of(&line).end > 20, "the letters and the rule, got {line:?}");
    assert!(line.h > 17, "not the rule alone, got {line:?}");
}

#[test]
fn real_large_type_keeps_the_dots_of_its_is() {
    let (rgb, w, h) = font();
    // The dots are rows 65 to 68, the body 71 to 88.
    let line = settle(&rgb, w, h, &Bounds { x: 2, y: 62, w: 124, h: 30 });
    assert!(rows_of(&line).start <= 65 && rows_of(&line).end >= 89, "dots and body, got {line:?}");
}

#[test]
fn real_accents_stay_with_their_line() {
    let (rgb, w, h) = font();
    // The accents begin at row 31, the baseline is row 46.
    let line = settle(&rgb, w, h, &Bounds { x: 2, y: 28, w: 124, h: 22 });
    assert!(rows_of(&line).start <= 31 && rows_of(&line).end >= 47, "accents and letters, got {line:?}");
}
