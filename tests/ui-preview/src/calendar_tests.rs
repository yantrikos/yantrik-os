//! Calendar at its real size with a full day. On VM 520 a day with 30 events stretched the
//! month grid's rows to ~300px each, so two weeks filled the window and the rest of the month
//! was below the bottom edge.

use super::*;

fn days() -> slint::ModelRc<CalendarDay> {
    // September 2026 starts on a Tuesday: two leading blanks, 30 days, blanks to 42.
    let rows: Vec<CalendarDay> = (0..42)
        .map(|i| {
            let n = i as i32 - 1;
            let real = (1..=30).contains(&n);
            CalendarDay {
                day_number: if real { n } else { 0 },
                is_today: n == 30,
                is_selected: n == 30,
                is_current_month: real,
                has_events: n == 30,
                event_count: if n == 30 { 30 } else { 0 },
                lines: Default::default(),
            }
        })
        .collect();
    Rc::new(slint::VecModel::from(rows)).into()
}

fn rows(n: usize) -> slint::ModelRc<DayRow> {
    let rows: Vec<DayRow> = (0..n)
        .map(|i| DayRow {
            kind: 0,
            id: i as i32,
            start: "08:00".into(),
            end: "08:30".into(),
            length: "30 min".into(),
            title: format!("Load test {i}").into(),
            r#where: Default::default(),
            note: Default::default(),
            overlap: Default::default(),
            by_y: Default::default(),
            by_id: Default::default(),
            past: false,
        })
        .collect();
    Rc::new(slint::VecModel::from(rows)).into()
}

fn save(p: &slint::SharedPixelBuffer<slint::Rgb8Pixel>, path: &str) -> Result<(), Box<dyn std::error::Error>> {
    let f = BufWriter::new(File::create(path)?);
    let mut e = png::Encoder::new(f, 1100, 720);
    e.set_color(png::ColorType::Rgb);
    e.set_depth(png::BitDepth::Eight);
    e.write_header()?.write_image_data(p.as_bytes())?;
    Ok(())
}

pub fn run(w: &MinimalSoftwareWindow, output: &str) -> Result<(), Box<dyn std::error::Error>> {
    let ui = CalendarProbe::new()?;
    ui.show()?;
    w.set_size(slint::PhysicalSize::new(1100, 720));
    let draw = || {
        let mut p = slint::SharedPixelBuffer::<slint::Rgb8Pixel>::new(1100, 720);
        for _ in 0..3 {
            slint::platform::update_timers_and_animations();
            w.request_redraw();
            w.draw_if_needed(|r| { r.render(p.make_mut_slice(), 1100); });
        }
        p
    };
    ui.set_days(days());
    let stem = output.trim_end_matches(".png");
    for (label, n_events, notice) in [
        ("empty", 0, ""),
        ("events", 30, ""),
        ("both", 30, "Kept “Load test 0”. refuse.py asked to delete it, but on its own it may only delete events it made. Delete it yourself if you want it gone."),
    ] {
        ui.set_rows(rows(n_events));
        ui.set_notice(notice.into());
        // A refusal is about one event, so it draws as information with "Open event".
        ui.set_notice_event(if notice.is_empty() { "" } else { "evt-load-0" }.into());
        let p = draw();
        save(&p, &format!("{stem}-{label}.png"))?;
        println!("{label}: screen {}px", ui.get_screen_h());
    }
    Ok(())
}
