use super::*;

/// The Weather screen at the app's own default window (issue #220, then #1711): there is no rail,
/// so the forecast has the whole window at every width. At 1000×720 and at 1400 the content is
/// the window's own width and the measured pairs keep three to a row; the assistant's one action
/// is drawn once, under the conditions, while the question is on offer.
pub fn run(window: &MinimalSoftwareWindow) -> Result<(), Box<dyn std::error::Error>> {
    let ui = WeatherProbe::new()?;
    fixture(&ui);
    ui.show()?;
    window.set_size(slint::PhysicalSize::new(1000, 720));
    let settle = |w: u32, h: u32| {
        for _ in 0..8 {
            slint::platform::update_timers_and_animations();
            let mut p = slint::SharedPixelBuffer::<slint::Rgb8Pixel>::new(w, h);
            window.request_redraw();
            window.draw_if_needed(|r| { r.render(p.make_mut_slice(), w as usize); });
            std::thread::sleep(std::time::Duration::from_millis(60));
        }
    };
    settle(1000, 720);
    let mut problems: Vec<String> = vec![];

    let columns = ui.get_pairs_columns();
    if columns != 3 {
        problems.push(format!("at 1000x720 the measured pairs are {columns} to a row; the whole window holds three"));
    }
    let content = ui.get_content_width();
    if (content - 1000.0).abs() > 1.0 {
        problems.push(format!("at 1000x720 the content is {content}px wide; with no rail it is the window's 1000"));
    }
    if !ui.get_advice_shown() {
        problems.push("at 1000x720 with the question on offer the assistant's action is not drawn".into());
    }

    // A wide window keeps three columns and the whole width.
    ui.set_canvas_width(1400.0);
    window.set_size(slint::PhysicalSize::new(1400, 720));
    settle(1400, 720);
    let content = ui.get_content_width();
    if ui.get_pairs_columns() != 3 || (content - 1400.0).abs() > 1.0 {
        problems.push(format!("at 1400 wide the pairs ({}) or the content ({content}px) are not three columns over the whole window", ui.get_pairs_columns()));
    }

    // Nothing on offer: no action, and no space held for one.
    ui.set_agent_suggestions(slint::ModelRc::new(slint::VecModel::from(Vec::<AgentSuggestion>::new())));
    settle(1400, 720);
    if ui.get_advice_shown() {
        problems.push("with no question on offer the assistant's block is still drawn".into());
    }

    assert!(problems.is_empty(), "Weather at the default window:\n{}", problems.join("\n"));
    println!("PASS: Weather gives the forecast the whole window, three measured pairs a row, at 1000x720 and at 1400");
    Ok(())
}

fn fixture(ui: &WeatherProbe) {
    ui.set_current(WeatherCurrent {
        temperature: "22°C".into(),
        feels_like: "23°C".into(),
        condition: "Partly cloudy".into(),
        icon: "partly".into(),
        location: "London".into(),
        humidity: "76%".into(),
        wind_speed: "11 km/h".into(),
        wind_direction: "SE".into(),
        uv_index: "3".into(),
        visibility: "16 km".into(),
        pressure: "1009 hPa".into(),
        cloud_cover: "53%".into(),
        dew_point: "17°".into(),
        sunrise: "06:52".into(),
        sunset: "18:41".into(),
        is_day: false,
        is_loading: false,
        error_text: "".into(),
    });
    let hours: Vec<WeatherHourly> = (0..12)
        .map(|i| WeatherHourly {
            time: if i == 0 { "Now".into() } else { format!("{:02}:00", (21 + i) % 24).into() },
            icon: "partly".into(),
            temp: "22°".into(),
            precip: if (i * 7) % 40 >= 10 { format!("{}%", (i * 7) % 40).into() } else { "".into() },
            is_current: i == 0,
            temp_value: 22.0 - (i as f32) * 0.2,
            t_min: 19.0,
            t_max: 23.0,
        })
        .collect();
    ui.set_hourly(slint::ModelRc::new(slint::VecModel::from(hours)));
    let days: Vec<WeatherDaily> = ["Today", "Wed", "Thu", "Fri", "Sat"]
        .iter()
        .enumerate()
        .map(|(i, d)| WeatherDaily {
            day_name: (*d).into(),
            icon: "rain".into(),
            high: format!("{}°", 26 - i).into(),
            low: format!("{}°", 16 - i % 2).into(),
            precip_chance: if i % 2 == 0 { "2.4mm".into() } else { "".into() },
            high_value: 26.0 - i as f32,
            low_value: 16.0,
            temp_range_min: 0.2,
            temp_range_max: 0.9 - i as f32 * 0.1,
        })
        .collect();
    ui.set_daily(slint::ModelRc::new(slint::VecModel::from(days)));
    ui.set_agent_suggestions(slint::ModelRc::new(slint::VecModel::from(vec![AgentSuggestion {
        id: "advise".into(),
        label: "What should I plan for?".into(),
        detail: "reads today's conditions".into(),
        icon: "spark".into(),
        running: false,
        proposes: false,
    }])));
}

/// Weather snapped to the layouts labwc offers (#505): a half, a quarter, a third. The measured
/// pairs fall to two a row where three would not fit, the forecast keeps the window's whole width. One still per size.
pub fn snapped(window: &MinimalSoftwareWindow, output: &str) -> Result<(), Box<dyn std::error::Error>> {
    let ui = WeatherProbe::new()?;
    fixture(&ui);
    ui.show()?;
    let mut problems = Vec::new();
    for (name, w, h) in [("half", 640u32, 728u32), ("quarter", 640, 364), ("third", 426, 728), ("default", 1000, 720), ("half-whole", 640, 2000), ("third-whole", 426, 2400)] {
        ui.set_canvas_width(w as f32);
        ui.set_canvas_height(h as f32);
        window.set_size(slint::PhysicalSize::new(w, h));
        let mut p = slint::SharedPixelBuffer::<slint::Rgb8Pixel>::new(w, h);
        for _ in 0..6 {
            slint::platform::update_timers_and_animations();
            p = slint::SharedPixelBuffer::<slint::Rgb8Pixel>::new(w, h);
            window.request_redraw();
            window.draw_if_needed(|r| { r.render(p.make_mut_slice(), w as usize); });
            std::thread::sleep(std::time::Duration::from_millis(40));
        }
        let path = output.replace(".png", &format!("-{name}.png"));
        let f = BufWriter::new(File::create(&path)?);
        let mut e = png::Encoder::new(f, w, h);
        e.set_color(png::ColorType::Rgb);
        e.set_depth(png::BitDepth::Eight);
        e.write_header()?.write_image_data(p.as_bytes())?;
        let columns = ui.get_pairs_columns();
        let room = w as f32;
        let expect_columns = if room < 560.0 + 48.0 { 2 } else { 3 };
        if columns != expect_columns {
            problems.push(format!("{name} ({w}x{h}): {columns} pairs to a row; {expect_columns} fit"));
        }
        let content = ui.get_content_width();
        if (content - room).abs() > 1.0 {
            problems.push(format!("{name} ({w}x{h}): the content is {content}px wide, not the {room}px the window leaves"));
        }
        println!("{name} {w}x{h}: {columns} pairs a row, content {content:.0}px");
    }
    assert!(problems.is_empty(), "Weather at snapped sizes:\n{}", problems.join("\n"));
    println!("PASS: Weather reads at a half, a quarter and a third of the screen");
    Ok(())
}
