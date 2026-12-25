use super::*;
use slint::Model;

/// Without a viewport every frame is full size. Tab then moves the accent dot to the newly
/// selected window, and the baked rail strip is not made again.
#[test]
fn tab_moves_the_accent_dot_without_rebaking_the_strip() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::SwappedBuffers);
    slint::platform::set_platform(Box::new(Headless(window.clone()))).expect("one platform");
    let view = SwitcherView::new().expect("the switcher view");
    let mut s = Session::new(1, 14.0 * 60.0 + 30.0);
    let win = |id: u32, idle: u32| model::Window {
        id,
        app_id: "yantrik-notes".into(),
        title: format!("w{id}"),
        workspace: "Workspace 1".into(),
        current_workspace: true,
        minimized: false,
        focused_at_start: id == 1,
        idle_ms: idle,
    };
    s.windows = vec![win(1, 4 * 60_000), win(2, 90 * 60_000), win(3, 5 * 3_600_000), win(4, 9 * 3_600_000)];
    s.selected = Some(1);
    s.shown = true;
    s.place_springs();
    let mut rails = Rails::default();
    let (w, h) = (1280u32, 800u32);
    let on_dot = |view: &SwitcherView| -> f32 {
        let dots = view.get_dots();
        let on: Vec<Dot> = (0..dots.row_count()).filter_map(|i| dots.row_data(i)).filter(|d| d.on).collect();
        assert_eq!(on.len(), 1, "exactly one accent dot");
        on[0].x
    };
    fill(&view, &mut s, w, h, false, &mut rails);
    assert_eq!((view.get_position(), view.get_total()), (1, 4));
    assert_eq!(on_dot(&view), s.rail_x(0).unwrap() * (w as f32 / DESIGN.0));
    for want in [1usize, 2, 3, 0] {
        s.select(s.windows[want].id);
        fill(&view, &mut s, w, h, false, &mut rails);
        assert_eq!(view.get_position(), (want + 1) as i32);
        assert_eq!(on_dot(&view), s.rail_x(want).unwrap() * (w as f32 / DESIGN.0), "dot follows the selection to window {want}");
    }
    assert_eq!(rails.bakes, 1, "Tab does not bake the full-size strip again");
    // A glide frame bakes its own strip once; going back to full size reuses the first.
    fill(&view, &mut s, w / GLIDE_SCALE, h / GLIDE_SCALE, true, &mut rails);
    fill(&view, &mut s, w, h, false, &mut rails);
    fill(&view, &mut s, w / GLIDE_SCALE, h / GLIDE_SCALE, true, &mut rails);
    fill(&view, &mut s, w, h, false, &mut rails);
    assert_eq!(rails.bakes, 2, "one strip per size");

    // A sixth window counts even with no history and only five slots.
    s.windows.extend([win(5, 2 * 60_000), win(6, 0)]);
    s.selected = Some(6);
    s.place_springs();
    s.caption_was = None;
    fill(&view, &mut s, w, h, false, &mut rails);
    assert_eq!((view.get_position(), view.get_total()), (6, 6));
    assert!(!view.get_marker_on());
    assert_eq!(view.get_dots().row_count(), 5);
    assert_eq!(rails.bakes, 2);
}
