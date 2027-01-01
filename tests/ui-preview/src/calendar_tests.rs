//! Calendar at its real size with a full day. On VM 520 a day with 30 events stretched the
//! month grid's rows to ~300px each, so two weeks filled the window and the rest of the month
//! was below the bottom edge.

use super::*;
use slint::platform::WindowEvent;

fn scroll_to_end(w: &MinimalSoftwareWindow, x: f32, y: f32) {
    let position = slint::LogicalPosition::new(x, y);
    w.dispatch_event(WindowEvent::PointerMoved { position });
    w.dispatch_event(WindowEvent::PointerScrolled {
        position,
        delta_x: 0.,
        delta_y: -4000.,
    });
}

fn days() -> slint::ModelRc<CalendarDay> {
    // August 2026 starts on Saturday. The last two days need a sixth row.
    let rows: Vec<CalendarDay> = (0..42)
        .map(|i| {
            let n = i - 5;
            let real = (1..=31).contains(&n);
            CalendarDay {
                day_number: if real { n } else { 0 },
                is_today: n == 19,
                is_selected: n == 19,
                is_current_month: real,
                has_events: n == 19,
                event_count: if n == 19 { 30 } else { 0 },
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
            past: false,
        })
        .collect();
    Rc::new(slint::VecModel::from(rows)).into()
}

fn save(
    p: &slint::SharedPixelBuffer<slint::Rgb8Pixel>,
    path: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    let f = BufWriter::new(File::create(path)?);
    let mut e = png::Encoder::new(f, p.width(), p.height());
    e.set_color(png::ColorType::Rgb);
    e.set_depth(png::BitDepth::Eight);
    e.write_header()?.write_image_data(p.as_bytes())?;
    Ok(())
}

pub fn run(w: &MinimalSoftwareWindow, output: &str) -> Result<(), Box<dyn std::error::Error>> {
    let ui = CalendarProbe::new()?;
    ui.show()?;
    let draw = |width: u32, height: u32| {
        ui.set_canvas_width(width as f32);
        ui.set_canvas_height(height as f32);
        w.set_size(slint::PhysicalSize::new(width, height));
        let mut p = slint::SharedPixelBuffer::<slint::Rgb8Pixel>::new(width, height);
        for _ in 0..3 {
            slint::platform::update_timers_and_animations();
            w.request_redraw();
            w.draw_if_needed(|r| {
                r.render(p.make_mut_slice(), width as usize);
            });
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
        let p = draw(1100, 720);
        save(&p, &format!("{stem}-{label}.png"))?;
        println!("{label}: screen {}px", ui.get_screen_h());
    }
    draw(640, 400);
    click(w, 84., 118.);
    assert!(ui.get_opened_notice(), "Open event in the refusal banner");
    ui.set_notice("".into());
    ui.set_notice_event("".into());
    for (height, last_x, last_y, new_y) in [(692, 143., 318., 386.), (400, 73., 365., 84.)] {
        ui.set_picked(0);
        let p = draw(640, height);
        save(&p, &format!("{stem}-640x{height}.png"))?;
        click(w, last_x, last_y);
        assert_eq!(ui.get_picked(), 31, "last week at 640x{height}");

        // At 640 the old layout placed New outside the window. Also exercise
        // the week and day panes: their hour grids must leave room for the ledger.
        for mode in 0..3 {
            ui.set_mode(mode);
            ui.set_saved(false);
            draw(640, height);
            click(w, 590., new_y);
            assert!(ui.get_editing(), "New at 640x{height}, mode {mode}");
            draw(640, height);
            if height == 400 && mode == 0 {
                scroll_to_end(w, 475., 190.);
                draw(640, height);
                click(w, 380., 287.);
                key(w, "x".into());
            }
            click(w, 470., height as f32 - 34.);
            assert!(ui.get_saved(), "Save at 640x{height}, mode {mode}");
            if height == 400 && mode == 0 {
                assert_eq!(
                    ui.get_saved_notes(),
                    "x",
                    "Notes scroll into reach above Save"
                );
            }
            ui.set_editing(false);
        }
        ui.set_mode(0);
    }

    draw(640, 400);
    click(w, 474., 24.);
    draw(640, 400);
    click(w, 226., 192.);
    assert_eq!(
        ui.get_template_minutes(),
        120,
        "Focus Time in the second row"
    );

    // Scroll only the ledger. The last event must be actionable and the
    // month must still be in place when the pointer returns to it.
    draw(640, 400);
    scroll_to_end(w, 480., 243.);
    draw(640, 400);
    click(w, 608., 364.);
    assert_eq!(ui.get_deleted(), 29, "last event after scrolling");
    ui.set_picked(0);
    click(w, 73., 365.);
    assert_eq!(ui.get_picked(), 31);
    println!("PASS: six weeks, month/week/day New and Save, template reflow and independent ledger scrolling");
    Ok(())
}
