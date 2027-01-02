use super::*;

/// A directory of its own, removed after.
struct TempDir(PathBuf);
impl TempDir {
    fn new() -> TempDir {
        static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("yantrik-see-through-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }
    fn path(&self) -> &Path {
        &self.0
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// WCAG relative luminance of an sRGB colour (0..255).
fn luminance(c: [f32; 3]) -> f32 {
    let l = |v: f32| {
        let v = v / 255.0;
        if v <= 0.03928 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * l(c[0]) + 0.7152 * l(c[1]) + 0.0722 * l(c[2])
}

fn ratio(text: (u8, u8, u8), over: [f32; 3]) -> f32 {
    let t = luminance([text.0 as f32, text.1 as f32, text.2 as f32]);
    let b = luminance(over);
    let (hi, lo) = if t > b { (t, b) } else { (b, t) };
    (hi + 0.05) / (lo + 0.05)
}

/// `ground` drawn at `alpha` over a pure white wallpaper: the worst case.
fn over_white(ground: (u8, u8, u8), alpha: f32) -> [f32; 3] {
    [ground.0, ground.1, ground.2].map(|c| alpha * c as f32 + (1.0 - alpha) * 255.0)
}

#[test]
fn text_holds_4_5_to_1_over_white_at_the_strength_every_run_is_backed_to() {
    let r = ratio(KIT_DIMMEST_TEXT, over_white(KIT_GROUND, TEXT_ALPHA));
    assert!(r >= 4.5, "the kit's dimmest text over white at {TEXT_ALPHA} is {r:.2}:1");
    // And the strength is not slack: a little less fails, so the number is the measured one.
    let looser = ratio(KIT_DIMMEST_TEXT, over_white(KIT_GROUND, TEXT_ALPHA - 0.06));
    assert!(looser < 4.5, "{looser:.2}:1 at {} would hold, so TEXT_ALPHA is higher than it needs to be", TEXT_ALPHA - 0.06);
}

#[test]
fn at_the_lowest_setting_a_backed_run_reaches_the_text_strength() {
    // The ground at the lowest setting, the backing drawn over it: together they are TEXT_ALPHA.
    let ground = ground_alpha(LOWEST, LOWEST);
    assert_eq!(ground, 0.30);
    let backing = backing_alpha(ground);
    let together = 1.0 - (1.0 - ground) * (1.0 - backing);
    assert!((together - TEXT_ALPHA).abs() < 1e-4, "{together}");
    // Measured as drawn (the 8-bit alpha rounded up), the text over white at the lowest setting.
    let a = f32::from(backing_alpha_u8(ground)) / 255.0;
    let drawn = 1.0 - (1.0 - ground) * (1.0 - a);
    let r = ratio(KIT_DIMMEST_TEXT, over_white(KIT_GROUND, drawn));
    assert!(r >= 4.5, "the dimmest text over white at the lowest setting is {r:.2}:1");
}

#[test]
fn an_unbacked_apps_lowest_setting_is_where_its_ground_alone_holds_the_contrast() {
    let r = ratio(KIT_DIMMEST_TEXT, over_white(KIT_GROUND, ground_alpha(UNBACKED_LOWEST, UNBACKED_LOWEST)));
    assert!(r >= 4.5, "{r:.2}:1 at {UNBACKED_LOWEST}%");
    assert!(UNBACKED_LOWEST as f32 / 100.0 >= TEXT_ALPHA);
}

#[test]
fn a_ground_that_is_strong_enough_needs_no_backing_and_opaque_is_opaque() {
    assert_eq!(backing_alpha(1.0), 0.0);
    assert_eq!(backing_alpha(TEXT_ALPHA), 0.0);
    assert_eq!(backing_alpha_u8(1.0), 0);
    assert_eq!(ground_alpha(FULL, LOWEST), 1.0, "100% draws what it always drew");
    let mut last = 1.0;
    for p in LOWEST..=FULL {
        let b = backing_alpha(ground_alpha(p, LOWEST));
        assert!(b <= last, "more ground never needs more backing");
        last = b;
    }
}

#[test]
fn the_default_applies_to_an_app_not_set_by_hand_and_the_app_wins() {
    assert_eq!(resolve(None, None, UNBACKED_LOWEST), 100, "nothing set: opaque");
    assert_eq!(resolve(None, Some(85), UNBACKED_LOWEST), 85, "the default");
    assert_eq!(resolve(Some(90), Some(85), UNBACKED_LOWEST), 90, "the app's own wins over the default");
    assert_eq!(resolve(Some(100), Some(85), UNBACKED_LOWEST), 100, "100 set by hand is a choice too");
    assert_eq!(resolve(None, Some(40), UNBACKED_LOWEST), UNBACKED_LOWEST, "held to the app's range");
    assert_eq!(resolve(None, Some(40), LOWEST), 40);
}

#[test]
fn every_window_starts_at_95_where_a_graphics_card_draws_and_solid_where_none_does() {
    assert_eq!(default_on(Some(false), None), Some(FIRST));
    assert_eq!(default_on(Some(false), Some(88)), Some(88));
    assert_eq!(default_on(Some(false), Some(30)), Some(DEFAULT_LOWEST), "Settings offers 80 to 100");
    assert_eq!(default_on(Some(true), Some(88)), None, "never software OpenGL for a default");
    assert_eq!(default_on(None, None), None);
}

#[test]
fn a_window_is_never_less_solid_than_its_colours_need() {
    let mut s = state(None, Some(80), None);
    s.floor = 84;
    assert_eq!(s.view().alpha, 0.84);
    s.default = Some(95);
    assert_eq!(s.view().alpha, 0.95);
    // The Terminal backs its own text.
    s.min = LOWEST;
    s.default = Some(40);
    assert_eq!(s.view().alpha, 0.40);
}

fn state(kept: Option<i64>, default: Option<i64>, file: Option<PathBuf>) -> State {
    State { name: "Notes".into(), min: UNBACKED_LOWEST, kept, default, floor: 0, alpha_now: true, processor: false, for_mind: false, preview: None, file }
}

#[test]
fn reset_all_is_the_absence_of_the_apps_files_and_every_window_follows_the_default() {
    let dir = TempDir::new();
    let file = dir.path().join(FILE);
    let mut notes = state(None, Some(90), Some(file.clone()));
    assert_eq!(notes.percent(), 90, "follows the default");
    assert!(notes.set(85));
    assert_eq!(notes.percent(), 85, "set by hand");
    assert_eq!(read_file(&file), Some(85), "and kept");
    // Settings > Appearance moves the default: the hand-set app does not follow it.
    notes.default = Some(95);
    assert_eq!(notes.percent(), 85);
    // Reset all: the shell removes the per-app files; the next start reads none.
    std::fs::remove_file(&file).unwrap();
    assert_eq!(read_file(&file), None);
    let after = state(read_file(&file), Some(95), Some(file));
    assert_eq!(after.percent(), 95, "every window follows the default again");
}

#[test]
fn a_setting_is_held_to_the_range_and_a_same_setting_changes_nothing() {
    let mut s = state(None, None, None);
    assert!(s.set(10), "held to the app's lowest");
    assert_eq!(s.percent(), UNBACKED_LOWEST);
    assert!(!s.set(UNBACKED_LOWEST), "the same again is no change");
    assert_eq!((step_of(UNBACKED_LOWEST, s.min), step_of(100, s.min)), (20, 0), "right is more see-through");
    for p in UNBACKED_LOWEST..=FULL {
        assert_eq!(percent_of(step_of(p, s.min), s.min), p);
    }
    assert_eq!((percent_of(-3, 30), percent_of(900, 30)), (100, 30));
    assert_eq!(readout(5, 30), "70%", "held to the floor first");
}

#[test]
fn files_are_never_trusted_past_their_shape() {
    assert_eq!(parse(r#"{"percent": 70}"#), Some(70));
    for bad in ["", "70", r#"{"percent": "70"}"#, r#"{"percent": 0}"#, r#"{"percent": 101}"#, r#"{"percent": 70.5}"#, r#"{"x": 1}"#, "{"] {
        assert_eq!(parse(bad), None, "{bad:?}");
    }
    assert_eq!(read_file(Path::new("/nonexistent/see-through.json")), None);
}

#[test]
fn the_view_says_what_the_window_draws_and_when_it_costs() {
    let mut s = state(Some(90), None, None);
    let v = s.view();
    assert_eq!((v.alpha, v.step, v.max_step, v.readout.as_str(), v.note.as_str()), (0.9, 10, 20, "10%", ""));
    s.alpha_now = false;
    assert_eq!(s.view().note, "Takes effect the next time Notes opens", "a window on the software renderer says so");
    s.alpha_now = true;
    s.processor = true;
    assert_eq!(s.view().note, COST, "the processor draws: the cost line");
    s.processor = false;
    assert_eq!(s.view().note, "", "a GPU draws: no line");
    s.alpha_now = false;
    s.processor = true;
    assert_eq!(s.view().note, format!("Takes effect the next time Notes opens\n{COST}"));
    s.kept = Some(100);
    assert_eq!(s.view().note, COST, "opaque needs no next-open note, and the cost is still true of the session");
    assert_eq!(s.view().alpha, 1.0);
}

#[test]
fn the_session_draws_on_the_processor_when_it_asks_for_software_gl_or_the_software_renderer() {
    assert!(processor_draws("1", ""));
    assert!(processor_draws("", "winit-software"));
    assert!(processor_draws("1", "winit-femtovg"));
    assert!(!processor_draws("", ""));
    assert!(!processor_draws("0", "winit-femtovg"));
    assert!(!processor_draws("", "winit"));
}

#[test]
fn alpha_is_wanted_below_a_hundred_only_and_the_software_renderer_has_none() {
    assert!(!wants_alpha(100));
    assert!(wants_alpha(99));
    assert!(!backend_has_alpha("winit-software"));
    assert!(backend_has_alpha("winit-femtovg"));
    assert!(backend_has_alpha(""));
}

#[test]
fn an_app_at_a_hundred_starts_on_the_session_renderer_and_one_below_on_femtovg() {
    use crate::boot::alpha_backend;
    for (percent, current, expect) in [
        (100, "winit-software", None),
        (99, "winit-software", Some("winit-femtovg")),
        (30, "winit-software", Some("winit-femtovg")),
        (99, "winit-femtovg", None),
        (99, "winit", None),
        (100, "", None),
    ] {
        assert_eq!(alpha_backend(wants_alpha(percent), current), expect, "{percent} on {current:?}");
    }
}

#[test]
fn a_minds_window_is_never_see_through_and_never_writes_the_persons_setting() {
    let dir = TempDir::new();
    let file = dir.path().join(FILE);
    write_file(&file, 70).unwrap();
    let mut s = state(read_file(&file), Some(90), Some(file.clone()));
    s.for_mind = true;
    assert_eq!(s.percent(), FULL);
    assert_eq!(s.view(), View::none());
    assert!(!s.set(100), "nothing is kept for a Mind's window");
    assert!(!s.set(85));
    assert_eq!(read_file(&file), Some(70), "the person's setting is as they left it");
}

#[test]
fn a_drag_is_a_preview_and_a_let_go_is_one_write() {
    let dir = TempDir::new();
    let file = dir.path().join(FILE);
    let mut s = state(None, None, Some(file.clone()));
    for step in 0..=20 {
        s.preview = Some(percent_of(step, s.min));
        assert_eq!(s.shown(), FULL - i64::from(step), "the window follows the hand: right lowers the kept level");
        assert_eq!(s.percent(), 100, "and nothing is kept");
    }
    assert_eq!(writes_to(&file), 0, "no write for any step of the drag");
    assert!(s.set(percent_of(7, s.min)));
    assert_eq!(writes_to(&file), 1, "one write, at the let go");
    assert_eq!(s.preview, None);
    assert!(!s.set(percent_of(7, s.min)));
    assert_eq!(writes_to(&file), 1, "the same level again writes nothing");
}

#[test]
fn a_huge_file_a_link_and_a_directory_read_as_nothing() {
    use std::os::unix::fs::{symlink, PermissionsExt as _};
    let dir = TempDir::new();
    let good = dir.path().join("good.json");
    write_file(&good, 70).unwrap();
    assert_eq!(read_file(&good), Some(70));
    assert_eq!(std::fs::metadata(&good).unwrap().permissions().mode() & 0o777, 0o600, "written 0600");
    let huge = dir.path().join("huge.json");
    std::fs::write(&huge, format!("{{\"percent\": 70, \"pad\": \"{}\"}}", "x".repeat(MAX_FILE as usize))).unwrap();
    assert_eq!(read_file(&huge), None, "over the cap");
    let link = dir.path().join("link.json");
    symlink(&good, &link).unwrap();
    assert_eq!(read_file(&link), None, "a link in its place is nothing");
    assert_eq!(read_file(dir.path()), None, "a directory is nothing");
}

#[test]
fn a_write_never_goes_through_a_link_left_where_the_file_goes() {
    use std::os::unix::fs::symlink;
    let dir = TempDir::new();
    let target = dir.path().join("precious");
    std::fs::write(&target, "keep").unwrap();
    let file = dir.path().join(FILE);
    symlink(&target, &file).unwrap();
    write_file(&file, 55).unwrap();
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "keep", "the link's target is untouched");
    assert_eq!(read_file(&file), Some(55), "the link is replaced by the file");
    let leftovers: Vec<_> = std::fs::read_dir(dir.path()).unwrap().filter_map(Result::ok).filter(|e| e.file_name().to_string_lossy().ends_with(".tmp")).collect();
    assert!(leftovers.is_empty(), "no temporary file is left");
}

#[test]
fn a_level_below_the_apps_floor_can_never_be_applied() {
    for (min, asked) in [(UNBACKED_LOWEST, 1), (UNBACKED_LOWEST, 79), (LOWEST, 1), (LOWEST, 29)] {
        let mut s = state(Some(asked), Some(asked), None);
        s.min = min;
        assert_eq!(s.percent(), min, "kept {asked} under a floor of {min}");
        assert_eq!(s.view().alpha, min as f32 / 100.0);
        s.preview = Some(asked);
        assert_eq!(s.shown(), min, "a preview is held too");
        s.kept = None;
        assert!(s.set(asked));
        assert_eq!(s.percent(), min);
    }
}

#[test]
fn the_row_reads_how_see_through_the_window_is_and_right_is_more() {
    // The kept levels 100, 69 and 30, read as the words say.
    assert_eq!(readout(100, LOWEST), "Solid");
    assert_eq!(readout(69, LOWEST), "31%");
    assert_eq!(readout(30, LOWEST), "70%");
    // The spoken value is the same text: the view's readout is what the header gives the reader.
    let mut s = state(Some(69), None, None);
    s.min = LOWEST;
    assert_eq!(s.view().readout, "31%");
    // Dragging right lowers the kept level; the left end is solid.
    assert_eq!(percent_of(0, LOWEST), 100);
    let mut last = 100;
    for step in 1..=70 {
        let p = percent_of(step, LOWEST);
        assert!(p < last, "step {step}");
        last = p;
    }
    assert_eq!(percent_of(70, LOWEST), 30, "the right end is the app's limit");
    assert_eq!(step_of(100, LOWEST), 0);
    assert_eq!(step_of(30, LOWEST), 70);
    // The Terminal's limit is 70% see-through, the others' 20%.
    assert_eq!(FULL - LOWEST, 70);
    assert_eq!(FULL - UNBACKED_LOWEST, 20);
}
