//! The wall's rows: pictures in order, packed into rows that fill the wall's width exactly.
//!
//! A row takes pictures until its width at the target height reaches the wall's width, and its
//! height is then set so the row fills the width. A row's height stays within 0.6 to 1.4 of the
//! target: a lone panorama is not blown up to fill (its tile is cut by `image-fit: cover`). The
//! last row, which never reaches the width, keeps the target height.

use chrono::{DateTime, Datelike, NaiveDate, TimeZone};

pub const DENSE: f32 = 110.0;
pub const WALL: f32 = 150.0;
pub const LARGE: f32 = 230.0;
pub const GAP: f32 = 4.0;

/// The target row height for the density control: 0 dense, 1 wall, 2 large.
pub fn target_height(density: i32) -> f32 {
    match density {
        0 => DENSE,
        2 => LARGE,
        _ => WALL,
    }
}

/// One picture to lay out: its id, its width over its height, and when it was taken (Unix seconds).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pic {
    pub id: u64,
    pub aspect: f32,
    pub time: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Tile {
    /// Where the picture is in the list given.
    pub index: usize,
    pub id: u64,
    pub width: f32,
    /// "Thu 10 Dec" on the first picture of a day; empty on the rest (see [`mark_days`]).
    pub day: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub height: f32,
    pub tiles: Vec<Tile>,
}

fn aspect_of(p: &Pic) -> f32 {
    if p.aspect.is_finite() && p.aspect > 0.0 {
        p.aspect
    } else {
        1.0
    }
}

/// `pics` (newest first, as they are to be shown) packed into rows for a wall `width` wide.
pub fn layout(pics: &[Pic], width: f32, target: f32, gap: f32) -> Vec<Row> {
    if pics.is_empty() || !(width > 0.0) || !(target > 0.0) {
        return Vec::new();
    }
    let mut rows = Vec::new();
    let mut start = 0;
    let mut sum = 0.0f32;
    for (i, p) in pics.iter().enumerate() {
        sum += aspect_of(p);
        let n = (i - start + 1) as f32;
        if sum * target + gap * (n - 1.0) >= width {
            rows.push(justified(pics, start, i + 1, sum, width, target, gap));
            start = i + 1;
            sum = 0.0;
        }
    }
    if start < pics.len() {
        let tiles = (start..pics.len())
            .map(|i| Tile { index: i, id: pics[i].id, width: aspect_of(&pics[i]) * target, day: String::new() })
            .collect();
        rows.push(Row { height: target, tiles });
    }
    rows
}

fn justified(pics: &[Pic], from: usize, to: usize, sum: f32, width: f32, target: f32, gap: f32) -> Row {
    let room = width - gap * ((to - from - 1) as f32);
    let height = (room / sum).clamp(target * 0.6, target * 1.4);
    // Widths share the room by aspect, so the row fills the wall exactly even when the height was
    // clamped (then the pictures are cut a little by `cover`).
    let tiles = (from..to)
        .map(|i| Tile { index: i, id: pics[i].id, width: room * aspect_of(&pics[i]) / sum, day: String::new() })
        .collect();
    Row { height, tiles }
}

/// The date a time falls on in `tz`.
pub fn local_date<Tz: TimeZone>(time: i64, tz: &Tz) -> NaiveDate {
    DateTime::from_timestamp(time, 0).unwrap_or_default().with_timezone(tz).date_naive()
}

/// "Thu 10 Dec", and "Thu 10 Dec 2025" when the year is not `this_year`.
pub fn day_label(date: NaiveDate, this_year: i32) -> String {
    if date.year() == this_year {
        date.format("%a %-d %b").to_string()
    } else {
        date.format("%a %-d %b %Y").to_string()
    }
}

/// Put the day on the first picture (in the order shown) of each local day.
pub fn mark_days<Tz: TimeZone>(rows: &mut [Row], pics: &[Pic], tz: &Tz, this_year: i32) {
    let dates: Vec<NaiveDate> = pics.iter().map(|p| local_date(p.time, tz)).collect();
    mark_days_dated(rows, &dates, this_year);
}

/// As [`mark_days`], with each picture's local date already known (`dates[i]` is the date of the
/// picture a tile's `index` names): a relayout then does no time-zone work.
pub fn mark_days_dated(rows: &mut [Row], dates: &[NaiveDate], this_year: i32) {
    let mut last: Option<NaiveDate> = None;
    for tile in rows.iter_mut().flat_map(|r| r.tiles.iter_mut()) {
        let date = dates[tile.index];
        if last != Some(date) {
            tile.day = day_label(date, this_year);
            last = Some(date);
        }
    }
}

/// The index of the first row holding a picture of `year`/`month` (local), for a click on the river.
pub fn first_row_of_month<Tz: TimeZone>(rows: &[Row], pics: &[Pic], tz: &Tz, year: i32, month: u32) -> Option<usize> {
    rows.iter().position(|r| {
        r.tiles.iter().any(|t| {
            let d = local_date(pics[t.index].time, tz);
            d.year() == year && d.month() == month
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::FixedOffset;

    fn pics(aspects: &[f32]) -> Vec<Pic> {
        aspects.iter().enumerate().map(|(i, a)| Pic { id: i as u64 + 1, aspect: *a, time: 1_000_000 - i as i64 }).collect()
    }

    fn row_width(r: &Row, gap: f32) -> f32 {
        r.tiles.iter().map(|t| t.width).sum::<f32>() + gap * (r.tiles.len() as f32 - 1.0)
    }

    #[test]
    fn every_full_row_fills_the_wall_exactly() {
        let p = pics(&[1.5, 1.0, 0.75, 1.78, 1.33, 1.0, 1.5, 0.66, 1.2, 1.9, 1.0, 1.0]);
        let rows = layout(&p, 1000.0, 150.0, 4.0);
        assert!(rows.len() >= 2);
        for r in &rows[..rows.len() - 1] {
            assert!((row_width(r, 4.0) - 1000.0).abs() < 0.01, "{r:?}");
            assert!(r.height >= 90.0 && r.height <= 210.0);
            // Height times aspect is each tile's width when not clamped.
            for t in &r.tiles {
                assert!((t.width - r.height * p[t.index].aspect).abs() < 0.05);
            }
        }
        let n: usize = rows.iter().map(|r| r.tiles.len()).sum();
        assert_eq!(n, p.len(), "every picture is in exactly one row, in order");
        let order: Vec<usize> = rows.iter().flat_map(|r| r.tiles.iter().map(|t| t.index)).collect();
        assert_eq!(order, (0..p.len()).collect::<Vec<_>>());
    }

    #[test]
    fn a_lone_panorama_is_clamped_and_still_fills() {
        let rows = layout(&pics(&[20.0, 1.0]), 1000.0, 150.0, 4.0);
        assert_eq!(rows[0].tiles.len(), 1);
        assert_eq!(rows[0].height, 90.0, "0.6 of the target, not 50");
        assert!((rows[0].tiles[0].width - 1000.0).abs() < 0.01, "the tile fills the row; cover cuts it");
    }

    #[test]
    fn the_last_row_keeps_the_target_height_and_is_not_stretched() {
        let rows = layout(&pics(&[1.0, 1.0, 1.0]), 1000.0, 150.0, 4.0);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].height, 150.0);
        assert!(rows[0].tiles.iter().all(|t| t.width == 150.0));
        assert!(row_width(&rows[0], 4.0) < 1000.0);
    }

    #[test]
    fn the_gap_comes_out_of_the_room() {
        // Two squares at target 150 in a 304 wall: 2*150 + 4 = 304 reaches it exactly.
        let rows = layout(&pics(&[1.0, 1.0, 1.0]), 304.0, 150.0, 4.0);
        assert_eq!(rows[0].tiles.len(), 2);
        assert_eq!(rows[0].height, 150.0);
        assert_eq!(rows[0].tiles[0].width, 150.0);
        // One pixel more wall and two squares and the gap no longer reach it: a third joins, and
        // the row is then made smaller to fit the three and their two gaps.
        let rows = layout(&pics(&[1.0, 1.0, 1.0]), 305.0, 150.0, 4.0);
        assert_eq!(rows[0].tiles.len(), 3);
        assert!((rows[0].height - (305.0 - 8.0) / 3.0).abs() < 0.01);
    }

    #[test]
    fn nothing_to_lay_out_is_no_rows() {
        assert!(layout(&[], 1000.0, 150.0, 4.0).is_empty());
        assert!(layout(&pics(&[1.0]), 0.0, 150.0, 4.0).is_empty());
        assert!(layout(&pics(&[f32::NAN, -1.0, 0.0]), 1000.0, 150.0, 4.0)[0].tiles.iter().all(|t| t.width == 150.0), "a bad aspect is a square");
    }

    #[test]
    fn densities_are_the_three_targets() {
        assert_eq!((target_height(0), target_height(1), target_height(2)), (110.0, 150.0, 230.0));
        assert_eq!(target_height(9), 150.0);
    }

    fn ts(y: i32, mo: u32, d: u32, h: u32, mi: u32, off_h: i32) -> i64 {
        // `off_h` 5 is +05:30 here, 0 is UTC.
        FixedOffset::east_opt(if off_h == 5 { 5 * 3600 + 1800 } else { off_h * 3600 }).unwrap().with_ymd_and_hms(y, mo, d, h, mi, 0).unwrap().timestamp()
    }

    #[test]
    fn a_day_is_labelled_once_across_midnight_and_the_year_end() {
        let tz = FixedOffset::east_opt(5 * 3600 + 1800).unwrap(); // +05:30
        let times = [
            ts(2026, 12, 10, 23, 59, 5),  // Thu 10 Dec (local)
            ts(2026, 12, 10, 0, 1, 5),    // same local day
            ts(2026, 12, 9, 23, 59, 5),   // Wed 9 Dec: midnight between
            ts(2026, 1, 1, 0, 0, 5),      // Thu 1 Jan 2026
            ts(2025, 12, 31, 23, 59, 5),  // Wed 31 Dec 2025, last year: year shown
        ];
        let p: Vec<Pic> = times.iter().enumerate().map(|(i, t)| Pic { id: i as u64, aspect: 1.0, time: *t }).collect();
        let mut rows = layout(&p, 10_000.0, 150.0, 4.0);
        mark_days(&mut rows, &p, &tz, 2026);
        let days: Vec<&str> = rows.iter().flat_map(|r| r.tiles.iter().map(|t| t.day.as_str())).collect();
        assert_eq!(days, ["Thu 10 Dec", "", "Wed 9 Dec", "Thu 1 Jan", "Wed 31 Dec 2025"]);
    }

    #[test]
    fn the_local_zone_decides_the_day_not_utc() {
        // 20:00 UTC on 9 Dec is already 10 Dec in +05:30.
        let t = 1_796_760_000i64; // 2026-12-08 20:00:00 UTC
        let utc = FixedOffset::east_opt(0).unwrap();
        let ist = FixedOffset::east_opt(5 * 3600 + 1800).unwrap();
        assert_eq!(day_label(local_date(t, &utc), 2026), "Tue 8 Dec");
        assert_eq!(day_label(local_date(t, &ist), 2026), "Wed 9 Dec");
    }

    #[test]
    fn a_month_finds_its_first_row() {
        let tz = FixedOffset::east_opt(0).unwrap();
        let p = vec![
            Pic { id: 1, aspect: 1.0, time: ts(2026, 12, 3, 9, 0, 0) },
            Pic { id: 2, aspect: 1.0, time: ts(2026, 11, 30, 9, 0, 0) },
            Pic { id: 3, aspect: 1.0, time: ts(2026, 11, 2, 9, 0, 0) },
        ];
        let rows = layout(&p, 300.0, 150.0, 4.0);
        assert_eq!(rows.len(), 2);
        assert_eq!(first_row_of_month(&rows, &p, &tz, 2026, 12), Some(0));
        assert_eq!(first_row_of_month(&rows, &p, &tz, 2026, 11), Some(0), "row 0 holds the 30 Nov picture");
        assert_eq!(first_row_of_month(&rows, &p, &tz, 2026, 10), None);
    }
}
