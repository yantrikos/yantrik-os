//! The desk's fixed scenes (S18, design/living/plan.md), drawn from fixture data through the real
//! FirstLightDesk and StatusBar: `desk-today`, `desk-tomorrow`, `desk-brief`, `desk-nocal`,
//! `desk-offline`, `desk-bright` (rows over a flat light ground). Each states what it asserts about the picture as well as drawing it: the rows
//! are read back from the global, so a scene that stops showing them fails here and not only to an
//! eye.
//!
//!   cargo run --manifest-path tests/ui-preview/Cargo.toml --profile fast -- target/desk-today.png 1280 800 desk-today
use super::*;
use slint::{Model, ModelRc, VecModel};

fn row(title: &str, when: &str, tomorrow: bool, prepared: bool) -> DeskNextRow {
    let (hour, minute) = when.split_once(':').unwrap();
    let minute = hour.parse::<i32>().unwrap() * 60 + minute.parse::<i32>().unwrap();
    DeskNextRow { title: title.into(), when: when.into(), minute, tomorrow, prepared }
}

fn brief() -> MeetingBriefData {
    let line = |heading: &str, text: &str, row: i32| BriefLineData {
        heading: heading.into(),
        text: text.into(),
        row,
        kind: if row >= 0 { "email".into() } else { "".into() },
    };
    MeetingBriefData {
        id: "meeting:e1:1".into(),
        title: "Design review".into(),
        when: "10:00\u{2013}10:30, in 9 min".into(),
        place: "".into(),
        people: "With Maya Chen".into(),
        lines: ModelRc::new(VecModel::from(vec![
            line("LAST EMAILS WITH THEM", "Maya \u{b7} Slides \u{b7} 2 d", 0),
            line("ABOUT", "Bring the numbers.", -1),
        ])),
        note: "".into(),
    }
}

pub fn run(window: &MinimalSoftwareWindow, output: &str, width: u32, height: u32, scene: &str) -> Result<(), Box<dyn std::error::Error>> {
    let ui = DeskProbe::new()?;
    ui.set_bright(scene == "desk-bright");
    ui.show()?;
    window.set_size(slint::PhysicalSize::new(width, height));

    let net = ui.global::<NetworkState>();
    net.set_mark(if scene == "desk-offline" { "offline" } else { "wifi" }.into());
    net.set_bars(4);
    net.set_online(scene != "desk-offline");
    net.set_tooltip(if scene == "desk-offline" { "Offline" } else { "Home Wi-Fi" }.into());

    // The sentence is about the 10:00 review; it is never one of the rows.
    let line = ui.global::<OneLineState>();
    line.set_id("n1".into());
    line.set_thing("Design review".into());
    line.set_first("Design review is at 10,".into());
    line.set_second("and I can get it ready.".into());
    line.set_show_label("Show me the note".into());
    line.set_show("open".into());

    let rows = match scene {
        "desk-today" | "desk-offline" => vec![row("Stand-up", "11:30", false, false), row("Lunch with Ravi", "13:00", false, true), row("Dentist", "16:00", false, false)],
        "desk-tomorrow" | "desk-bright" => vec![row("Dentist", "16:00", false, false), row("Planning", "09:00", true, false), row("Budget review", "11:00", true, true)],
        _ => vec![],
    };
    let shown = rows.len();
    ui.global::<DeskNextState>().set_now_minute(9 * 60 + 51);
    ui.global::<DeskNextState>().set_rows(ModelRc::new(VecModel::from(rows)));
    if scene == "desk-brief" {
        ui.global::<MeetingBriefState>().set_cards(ModelRc::new(VecModel::from(vec![brief()])));
    }

    slint::platform::update_timers_and_animations();
    let mut pixels = slint::SharedPixelBuffer::<slint::Rgb8Pixel>::new(width, height);
    window.request_redraw();
    assert!(window.draw_if_needed(|renderer| {
        renderer.render(pixels.make_mut_slice(), width as usize);
    }));
    assert_eq!(ui.global::<DeskNextState>().get_rows().row_count(), shown, "{scene}: the rows the scene stated");
    let mut encoder = png::Encoder::new(BufWriter::new(File::create(output)?), width, height);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header()?.write_image_data(pixels.as_bytes())?;
    println!("Rendered {output} ({width}x{height}) {scene}");
    Ok(())
}
