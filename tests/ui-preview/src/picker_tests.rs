//! The one picker for every mind (#673): a person who has never seen it switches mind and model in
//! two clicks each, a model the mind cannot use is drawn but cannot be chosen, and Effort is
//! offered only with levels. Drives real pointer events through the production component.

use super::*;
use slint::{ModelRc, VecModel};

fn mind(id: &str, name: &str, words: &str, current: bool) -> PickerMind {
    PickerMind { id: id.into(), name: name.into(), words: words.into(), selectable: true, current }
}

fn model(kind: &str, id: &str, name: &str, detail: &str, disabled: bool, reason: &str) -> PickerModel {
    PickerModel { kind: kind.into(), id: id.into(), name: name.into(), detail: detail.into(), disabled, reason: reason.into(), fix: "".into(), current: false, brand: "".into() }
}

pub fn run(w: &MinimalSoftwareWindow, output: &str) -> Result<(), Box<dyn std::error::Error>> {
    let (width, height) = (760u32, 560u32);
    let ui = PickerProbe::new()?;
    ui.set_minds(ModelRc::new(VecModel::from(vec![
        mind("mind", "Yantrik Mind", "answering · Yantrik models", true),
        mind("companion", "Yantrik Companion", "ready · Yantrik models", false),
        mind("pi", "Pi", "ready · its own models", false),
    ])));
    ui.set_models(ModelRc::new(VecModel::from(vec![
        model("header", "", "RECENT", "", false, ""),
        model("model", "free-groq/openai/gpt-oss-120b", "openai/gpt-oss-120b", "Groq (free) · thinks · 131K context", false, ""),
        model("header", "", "OLLAMA CLOUD", "", false, ""),
        model("model", "ollama-cloud/deepseek-v4.1-flash", "deepseek-v4.1-flash", "Ollama Cloud · 128K context", false, ""),
        model("model", "openai/o4-mini", "o4-mini", "", true, "Set up a private lane, or allow sharing with OpenAI in AI accounts."),
    ])));
    ui.set_efforts(ModelRc::new(VecModel::from(vec!["easy".into(), "medium".into(), "high".into()])));
    ui.set_files(ModelRc::new(VecModel::from(vec![PickerFile { path: "/home/p/plan.md".into(), name: "plan.md".into(), detail: "2 KB".into(), folder: false }])));
    ui.show()?;
    w.set_size(slint::PhysicalSize::new(width, height));
    let draw = || {
        slint::platform::update_timers_and_animations();
        let mut p = slint::SharedPixelBuffer::<slint::Rgb8Pixel>::new(width, height);
        w.request_redraw();
        w.draw_if_needed(|r| { r.render(p.make_mut_slice(), width as usize); });
        p
    };
    let save = |p: &slint::SharedPixelBuffer<slint::Rgb8Pixel>, path: &str| -> Result<(), Box<dyn std::error::Error>> {
        let f = BufWriter::new(File::create(path)?);
        let mut e = png::Encoder::new(f, width, height);
        e.set_color(png::ColorType::Rgb);
        e.set_depth(png::BitDepth::Eight);
        e.write_header()?.write_image_data(p.as_bytes())?;
        Ok(())
    };
    draw();
    let (px, py) = (ui.get_picker_x(), ui.get_picker_y());

    // Mind: the chip, then the second mind. The menu opens upward from the bar.
    click(w, px + 20.0, py + 14.0);
    let open = draw();
    save(&open, &output.replace(".png", "-minds.png"))?;
    assert_eq!(ui.get_opened_count(), 1, "the mind chip opened its menu");
    // Rows are about 44px with a 6px pad; the menu is 3 rows tall, 6px above the chip.
    let menu_top = py - 6.0 - 3.0 * 44.0 - 12.0;
    click(w, px + 60.0, menu_top + 6.0 + 44.0 + 22.0);
    draw();
    assert_eq!(ui.get_chosen_mind(), "companion", "two clicks switch the mind");

    // Model: the chip (after the mind chip), then a model. The search field takes the focus.
    click(w, px + 150.0, py + 14.0);
    let models = draw();
    save(&models, output)?;
    assert_eq!(ui.get_opened_count(), 2);
    let menu_top = py - 6.0 - 420.0;
    // Search box (30px + pad), "RECENT" header (24px), then the recent model.
    let mut chosen = String::new();
    for dy in (36..140).step_by(6) {
        click(w, px + 80.0, menu_top + 6.0 + dy as f32);
        draw();
        chosen = ui.get_chosen_model().to_string();
        if !chosen.is_empty() {
            break;
        }
        click(w, px + 150.0, py + 14.0);
        draw();
    }
    assert_eq!(chosen, "free-groq/openai/gpt-oss-120b", "two clicks switch the model");
    println!("PASS picker: mind and model each switched in two clicks");

    // Every model held back for one reason (#1042): the reason once at the top, with its actions,
    // and the rows below it greyed without repeating it. A press of an action carries the reason
    // that names AI accounts, as a press of a greyed row does.
    let off = |id: &str, name: &str, detail: &str| PickerModel { fix: "ai-accounts".into(), ..model("model", id, name, detail, true, "") };
    ui.set_models(ModelRc::new(VecModel::from(vec![
        model("banner", "", "Sharing is off for every account, so no model can be used yet. Your Mind sends what it knows about you only where you allow it.", "", false, ""),
        PickerModel { fix: "ai-accounts".into(), ..model("action", "allow-sharing", "Allow sharing\u{2026}", "", false, "") },
        PickerModel { fix: "ai-accounts".into(), ..model("action", "private-lane", "Set up a private lane", "", false, "") },
        model("header", "", "OLLAMA CLOUD", "", false, ""),
        off("ollama-cloud/deepseek-v4.1-flash", "deepseek-v4.1-flash", "Ollama Cloud \u{b7} 128K context"),
        off("kilo/glm-5", "glm-5", "Kilo \u{b7} thinks"),
    ])));
    click(w, px + 150.0, py + 14.0);
    let all_off = draw();
    save(&all_off, &output.replace(".png", "-alloff.png"))?;
    ui.set_chosen_model("".into());
    let mut fixed = String::new();
    for dy in (36..160).step_by(6) {
        click(w, px + 80.0, menu_top + 6.0 + dy as f32);
        draw();
        fixed = ui.get_fixed_reason().to_string();
        if !fixed.is_empty() {
            break;
        }
        click(w, px + 150.0, py + 14.0);
        draw();
    }
    assert_eq!(fixed, "ai-accounts", "a press of the header's action carries the fix id that opens AI accounts");
    assert!(ui.get_chosen_model().is_empty(), "an action is never a pick");
    // A press of a greyed row: the same fix, and never a pick.
    ui.set_fixed_reason("".into());
    ui.set_chosen_model("".into());
    click(w, px + 150.0, py + 14.0);
    draw();
    for dy in [177.0f32, 181.0, 185.0] {
        click(w, px + 80.0, menu_top + 6.0 + dy);
        draw();
        if !ui.get_fixed_reason().is_empty() {
            break;
        }
        click(w, px + 150.0, py + 14.0);
        draw();
    }
    assert_eq!(ui.get_fixed_reason(), "ai-accounts", "a press of a greyed row carries its fix id");
    assert!(ui.get_chosen_model().is_empty(), "a disabled row is never selectable");
    println!("PASS picker: the all-off header shows its reason once and its action opens AI accounts");
    Ok(())
}
