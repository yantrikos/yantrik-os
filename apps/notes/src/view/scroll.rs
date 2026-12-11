//! How the keyboard moves the reading page: pure arithmetic on pixels, no clock. The window asks
//! with where the page is, how tall its window is and how tall the page is, and is told where the
//! page goes. Offsets are pixels from the top of the page (0 is the top).

/// One arrow-key press moves the page this far.
pub const LINE: f32 = 40.0;

/// The keys the page answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PageKey {
    PageDown,
    PageUp,
    LineDown,
    LineUp,
    Top,
    End,
}

impl PageKey {
    /// The window's number for a key (0 Page Down, Space; 1 Page Up, Shift+Space; 2 Down; 3 Up;
    /// 4 Home; 5 End).
    pub fn from_code(code: i32) -> Option<PageKey> {
        Some(match code {
            0 => PageKey::PageDown,
            1 => PageKey::PageUp,
            2 => PageKey::LineDown,
            3 => PageKey::LineUp,
            4 => PageKey::Top,
            5 => PageKey::End,
            _ => return None,
        })
    }
}

/// Where the page goes when `key` is pressed with the page at `offset`, in a window `view` tall,
/// over content `content` tall: kept between the top and the foot. A page is a window less one
/// line, so the line last read stays in view (never less than one line).
pub fn scrolled(key: PageKey, offset: f32, view: f32, content: f32) -> f32 {
    let last = (content - view).max(0.0);
    let page = (view - LINE).max(LINE);
    let target = match key {
        PageKey::PageDown => offset + page,
        PageKey::PageUp => offset - page,
        PageKey::LineDown => offset + LINE,
        PageKey::LineUp => offset - LINE,
        PageKey::Top => 0.0,
        PageKey::End => last,
    };
    if target.is_nan() {
        return 0.0;
    }
    target.clamp(0.0, last)
}

#[cfg(test)]
mod tests {
    use super::*;
    use PageKey::*;

    #[test]
    fn a_page_is_the_window_less_one_line() {
        assert_eq!(scrolled(PageDown, 0.0, 500.0, 2000.0), 460.0);
        assert_eq!(scrolled(PageUp, 1000.0, 500.0, 2000.0), 540.0);
    }

    #[test]
    fn a_line_is_forty_pixels() {
        assert_eq!(scrolled(LineDown, 100.0, 500.0, 2000.0), 140.0);
        assert_eq!(scrolled(LineUp, 100.0, 500.0, 2000.0), 60.0);
    }

    #[test]
    fn home_and_end_go_to_the_top_and_the_foot() {
        assert_eq!(scrolled(Top, 700.0, 500.0, 2000.0), 0.0);
        assert_eq!(scrolled(End, 0.0, 500.0, 2000.0), 1500.0);
    }

    #[test]
    fn it_stops_at_both_ends() {
        assert_eq!(scrolled(PageUp, 100.0, 500.0, 2000.0), 0.0);
        assert_eq!(scrolled(LineUp, 0.0, 500.0, 2000.0), 0.0);
        assert_eq!(scrolled(PageDown, 1400.0, 500.0, 2000.0), 1500.0);
        assert_eq!(scrolled(LineDown, 1500.0, 500.0, 2000.0), 1500.0);
    }

    #[test]
    fn a_page_that_fits_does_not_move() {
        for key in [PageDown, PageUp, LineDown, LineUp, Top, End] {
            assert_eq!(scrolled(key, 0.0, 800.0, 300.0), 0.0);
            assert_eq!(scrolled(key, 50.0, 800.0, 300.0), 0.0, "a stale offset comes back to the top");
        }
    }

    #[test]
    fn a_tiny_window_still_moves_a_line_at_a_time() {
        assert_eq!(scrolled(PageDown, 0.0, 30.0, 2000.0), 40.0);
        assert_eq!(scrolled(PageDown, 0.0, f32::NAN, 2000.0), 0.0);
    }

    #[test]
    fn codes_map_to_keys() {
        assert_eq!(PageKey::from_code(0), Some(PageDown));
        assert_eq!(PageKey::from_code(5), Some(End));
        assert_eq!(PageKey::from_code(9), None);
    }
}
