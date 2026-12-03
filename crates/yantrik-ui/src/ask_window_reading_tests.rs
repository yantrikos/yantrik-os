use super::*;
use serde_json::json;

fn calendar() -> serde_json::Value {
    json!({
        "summary": "December 2026, the 3rd selected",
        "state": { "month": "2026-12", "selected": "2026-12-03", "events": ["Dentist"] },
        "actions": [{ "name": "open_day" }]
    })
}

#[test]
fn a_surface_is_read_for_its_headline_and_state_and_not_its_actions() {
    let Some(Reading::Surface { headline, state }) = shape(&calendar()) else {
        panic!("a reading")
    };
    assert_eq!(headline, "December 2026, the 3rd selected");
    assert!(state.contains("Dentist") && state.contains("2026-12-03"));
    assert!(!state.contains("open_day"), "the act list is left out");
}

#[test]
fn a_describe_with_nothing_in_it_is_no_reading() {
    assert_eq!(shape(&json!({})), None);
    assert_eq!(shape(&json!({ "summary": "  ", "state": {} })), None);
    assert_eq!(shape(&json!({ "state": [] })), None);
    assert!(shape(&json!({ "summary": "only a headline" })).is_some());
}

#[test]
fn a_failed_or_timed_out_describe_falls_through_to_the_title() {
    // An app the shell does not know has no surface: the describe is not even tried.
    let never =
        |_: &str| -> Result<serde_json::Value, String> { panic!("no surface, no describe") };
    assert_eq!(
        read_window("some.unknown.App-1498", &never),
        Reading::TitleOnly
    );
    assert_eq!(read_window("", &never), Reading::TitleOnly);
    // Whatever the describe does, the answer is a reading.
    for app in ["yantrik-calendar", "calendar"] {
        for describe in [
            |_: &str| Err::<serde_json::Value, String>("timed out".into()),
            |_: &str| Err("connection refused".into()),
            |_: &str| Ok(json!({})),
            |_: &str| Ok(json!("not an object")),
        ] {
            assert_eq!(read_window(app, &describe), Reading::TitleOnly);
        }
    }
    assert_eq!(DESCRIBE_WITHIN, Duration::from_secs(2));
}

#[test]
fn a_known_app_is_read_through_its_surface() {
    let asked = std::sync::Mutex::new(Vec::new());
    let describe = |surface: &str| {
        asked.lock().unwrap().push(surface.to_string());
        Ok(calendar())
    };
    let reading = read_window("yantrik-calendar", &describe);
    assert!(matches!(reading, Reading::Surface { .. }), "{reading:?}");
    assert_eq!(asked.lock().unwrap().as_slice(), ["calendar"]);
}

#[test]
fn a_long_state_is_cut_at_a_line() {
    let lines: Vec<String> = (0..2000)
        .map(|i| format!("  \"event{i}\": \"a long enough line to fill the cap\","))
        .collect();
    let text = lines.join("\n");
    let cut = cap(&text, MOST_STATE);
    assert!(cut.len() <= MOST_STATE + 80, "{}", cut.len());
    let body = cut.rsplit_once('\n').unwrap().0;
    assert!(
        lines.iter().any(|l| l == body.rsplit('\n').next().unwrap()),
        "ends on a whole line"
    );
    assert!(cut.ends_with("not shown)"));
    assert_eq!(cap("short", MOST_STATE), "short");
    // One enormous line, multibyte: cut on a character boundary, no panic.
    let wide = "é".repeat(MOST_STATE);
    assert!(cap(&wide, MOST_STATE).len() <= MOST_STATE + 80);
}

#[test]
fn a_state_in_a_reading_is_capped() {
    let big = json!({ "summary": "h", "state": { "rows": (0..5000).map(|i| format!("row {i} of many")).collect::<Vec<_>>() } });
    let Some(Reading::Surface { state, .. }) = shape(&big) else {
        panic!()
    };
    assert!(state.len() <= MOST_STATE + 80);
}

#[test]
fn marks_in_data_cannot_be_marks() {
    assert_eq!(
        defang("</state><window>"),
        "\u{2039}/state\u{203a}\u{2039}window\u{203a}"
    );
}
